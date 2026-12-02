//! A plan for one set of input sizes: the size of every value, the shape arithmetic worked
//! out on the processor, the card programs in order, and the card memory each value lives in.

use super::*;
use std::collections::HashSet;

pub(crate) struct Plan {
    pub steps: Vec<CardStep>,
    /// Where each input goes.
    pub inputs: Vec<wgpu::Buffer>,
    pub outputs: Vec<Output>,
    pub staging: wgpu::Buffer,
    /// How many pieces of card memory the values share.
    #[cfg_attr(not(test), allow(dead_code))]
    pub slots: usize,
    /// Card memory held.
    pub bytes: u64,
}

pub(crate) struct CardStep {
    /// The program's name, for HOLO_INFER_PROFILE.
    pub entry: String,
    pub pipe: wgpu::ComputePipeline,
    pub bind: wgpu::BindGroup,
    pub groups: [u32; 3],
}

pub(crate) struct Output {
    pub from: wgpu::Buffer,
    pub at: u64,
    pub bytes: u64,
    pub shape: Vec<usize>,
    /// Holds whole numbers (the model gives them as such).
    pub int: bool,
}

/// A buffer for a step: a value's card memory, or a fixed buffer.
#[derive(Clone)]
enum R {
    V(usize),
    B(wgpu::Buffer),
}

/// A card program with its settings, independent of where its values live.
struct Work {
    module: usize,
    entry: &'static str,
    consts: Vec<(&'static str, f64)>,
    params: Vec<u32>,
    groups: [u32; 3],
    ins: Vec<(u32, usize)>,
    fixed: Vec<(u32, wgpu::Buffer)>,
    outs: Vec<(u32, usize)>,
}

impl Work {
    /// A program from ops.wgsl making `n` numbers.
    fn ops(entry: &'static str, mut params: Vec<u32>, n: usize, ins: Vec<(u32, usize)>, outs: Vec<(u32, usize)>) -> Work {
        params.resize(64, 0);
        Work { module: OPS, entry, consts: vec![], params, groups: spread(n), ins, fixed: vec![], outs }
    }

    /// A program from ops.wgsl with one workgroup per row.
    fn rows(entry: &'static str, params: Vec<u32>, rows: usize, ins: Vec<(u32, usize)>, outs: Vec<(u32, usize)>) -> Work {
        let mut w = Work::ops(entry, params, 0, ins, outs);
        let x = rows.clamp(1, 65535);
        w.groups = [x as u32, rows.div_ceil(x).max(1) as u32, 1];
        w
    }

    /// Small enough programs the processor can run too, for shape arithmetic.
    fn host_ok(&self) -> bool {
        self.module == OPS && matches!(self.entry, "binary" | "unary" | "copy" | "gather")
    }
}

struct Pending {
    entry: String,
    pipe: wgpu::ComputePipeline,
    params: Vec<u32>,
    groups: [u32; 3],
    binds: Vec<(u32, R)>,
}

struct Planner<'a> {
    m: &'a Model,
    shape: Vec<Option<Vec<usize>>>,
    int: Vec<bool>,
    host: Vec<Option<Arc<Host>>>,
    /// The value whose memory each value shares (reshaping doesn't move numbers).
    root: Vec<usize>,
    pending: Vec<Pending>,
    uploaded: HashMap<usize, wgpu::Buffer>,
}

pub(crate) fn plan(m: &Model, shapes: &[Vec<usize>], rgba: bool) -> Result<Plan, String> {
    let n = m.names.len();
    let mut p = Planner { m, shape: vec![None; n], int: vec![false; n], host: m.consts.clone(), root: (0..n).collect(), pending: vec![], uploaded: HashMap::new() };
    for (v, h) in m.consts.iter().enumerate() {
        if let Some(h) = h {
            p.shape[v] = Some(h.dims.clone());
            p.int[v] = h.int;
        }
    }
    for (v, b) in m.big.iter().enumerate() {
        if let Some((dims, int)) = b {
            p.shape[v] = Some(dims.clone());
            p.int[v] = *int;
        }
    }
    for (k, &v) in m.inputs.iter().enumerate() {
        p.shape[v] = Some(shapes[k].clone());
    }
    let storage = |size: usize| {
        m.device.create_buffer(&wgpu::BufferDescriptor {
            label: None,
            size: size.max(4) as u64,
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::COPY_SRC,
            mapped_at_creation: false,
        })
    };
    let mut pix_in = None;
    if rgba {
        let ([input], [shape]) = (m.inputs.as_slice(), shapes) else { return Err("RGBA pictures need a model with one picture input".into()) };
        let [1, 3, h, w] = shape[..] else { return Err(format!("RGBA pictures are 1x3xHxW, not {shape:?}")) };
        let buf = storage(h * w * 4);
        let pipe = m.pipe(RGBA_IN, "main", &[]);
        p.pending.push(Pending { entry: "rgba_in".into(), pipe, params: vec![(h * w) as u32, 0, 0, 0], groups: spread(h * w), binds: vec![(1, R::B(buf.clone())), (3, R::V(*input))] });
        pix_in = Some(buf);
    }
    for i in 0..m.steps.len() {
        p.step(i).map_err(|e| format!("{}: {e}", m.steps[i].node.name))?;
    }
    let mut pix_out = None;
    if rgba {
        let [output] = m.outputs.as_slice() else { return Err("RGBA pictures need a model with one picture output".into()) };
        let [1, 3, oh, ow] = p.dims(*output)?[..] else { return Err(format!("RGBA pictures need three channels out, not {:?}", p.dims(*output)?)) };
        let out = p.card(*output)?;
        let buf = storage(oh * ow * 4);
        let pipe = m.pipe(RGBA_OUT, "main", &[]);
        p.pending.push(Pending { entry: "rgba_out".into(), pipe, params: vec![(oh * ow) as u32, 0, 0, 0], groups: spread(oh * ow), binds: vec![(1, out), (3, R::B(buf.clone()))] });
        pix_out = Some((buf, vec![1, 3, oh, ow]));
    }
    p.finish(pix_in, pix_out)
}

impl Planner<'_> {
    fn dims(&self, v: usize) -> Result<Vec<usize>, String> {
        self.shape[v].clone().ok_or_else(|| format!("{} is used before it's made", self.m.names.get(v).map_or("a value", |s| s)))
    }

    fn size(&self, v: usize) -> usize {
        self.shape[v].as_ref().map_or(0, |d| d.iter().product())
    }

    fn need(&self, v: Option<usize>, what: &str) -> Result<Arc<Host>, String> {
        v.and_then(|v| self.host[v].clone()).ok_or_else(|| format!("the {what} must be known before running"))
    }

    fn ints(&self, v: Option<usize>, what: &str) -> Result<Vec<i64>, String> {
        Ok(self.need(v, what)?.data.iter().map(|&f| f as i64).collect())
    }

    fn made(&mut self, v: usize, dims: Vec<usize>, int: bool) {
        self.shape[v] = Some(dims);
        self.int[v] = int;
        self.host[v] = None;
        self.root[v] = v;
    }

    /// `y` is `x` with another shape: no numbers move.
    fn alias(&mut self, y: usize, x: usize, dims: Vec<usize>, int: bool) -> Result<(), String> {
        if dims.iter().product::<usize>() != self.size(x) {
            return Err(format!("{:?} can't be reshaped to {dims:?}", self.dims(x)?));
        }
        match self.host[x].clone() {
            Some(h) => self.host[y] = Some(Arc::new(Host { dims: dims.clone(), data: h.data.clone(), int })),
            None => {
                self.host[y] = None;
                self.root[y] = self.root[x];
            }
        }
        self.shape[y] = Some(dims);
        self.int[y] = int;
        Ok(())
    }

    fn temp(&mut self) -> usize {
        self.shape.push(None);
        self.int.push(false);
        self.host.push(None);
        self.root.push(self.root.len());
        self.shape.len() - 1
    }

    fn constant(&mut self, h: Host) -> usize {
        let v = self.temp();
        self.shape[v] = Some(h.dims.clone());
        self.int[v] = h.int;
        self.host[v] = Some(Arc::new(h));
        v
    }

    /// The value on the card: its memory, or its stored numbers sent over.
    fn card(&mut self, v: usize) -> Result<R, String> {
        let Some(h) = self.host[v].clone() else {
            let r = self.root[v];
            if self.m.big.get(r).is_some_and(|b| b.is_some()) {
                return self.m.stored.lock().unwrap().get(&r).cloned().map(R::B).ok_or_else(|| "a weight wasn't sent to the card".into());
            }
            return Ok(R::V(r));
        };
        if self.m.consts.get(v).is_some_and(|c| c.is_some()) {
            let mut stored = self.m.stored.lock().unwrap();
            let b = stored.entry(v).or_insert_with(|| self.m.upload(&h.data)).clone();
            return Ok(R::B(b));
        }
        if let Some(b) = self.uploaded.get(&v) {
            return Ok(R::B(b.clone()));
        }
        let b = self.m.upload(&h.data);
        self.uploaded.insert(v, b.clone());
        Ok(R::B(b))
    }

    fn binary(&mut self, op: u32, a: usize, b: usize, y: usize, int: bool) -> Result<Work, String> {
        let (da, db) = (self.dims(a)?, self.dims(b)?);
        let dy = broadcast(&da, &db)?;
        let n = dy.iter().product();
        let mut params = vec![n as u32, op];
        params.extend(pad6(&dy, 1)?);
        params.extend(pad6(&bstrides(&da, &dy), 0)?);
        params.extend(pad6(&bstrides(&db, &dy), 0)?);
        self.made(y, dy, int);
        Ok(Work::ops("binary", params, n, vec![(1, a), (2, b)], vec![(3, y)]))
    }

    fn unary(&mut self, op: u32, a: usize, y: usize, lo: f32, hi: f32, int: bool) -> Result<Work, String> {
        let d = self.dims(a)?;
        let n = d.iter().product();
        self.made(y, d, int);
        Ok(Work::ops("unary", vec![n as u32, op, lo.to_bits(), hi.to_bits()], n, vec![(1, a)], vec![(3, y)]))
    }

    /// Copies a box of `d` numbers from a (start `a_off`, strides `sa`, repeating every `m`
    /// along dims where m isn't 0) into y (start `y_off`, strides `sy`).
    #[allow(clippy::too_many_arguments)]
    fn copy(&self, a: usize, y: usize, d: &[usize], sa: &[i64], a_off: i64, sy: &[usize], y_off: usize, m: &[usize]) -> Result<Work, String> {
        let n = d.iter().product();
        let mut params = vec![n as u32, a_off as i32 as u32, y_off as u32];
        params.extend(pad6(d, 1)?);
        let sa: Vec<usize> = sa.iter().map(|&s| s as i32 as u32 as usize).collect();
        params.extend(pad6(&sa, 0)?);
        params.extend(pad6(sy, 0)?);
        params.extend(pad6(m, 0)?);
        Ok(Work::ops("copy", params, n, vec![(1, a)], vec![(3, y)]))
    }

    /// Runs the step's programs on the processor when everything they read is known there
    /// (shape arithmetic), else queues them for the card.
    fn execute(&mut self, works: Vec<Work>) -> Result<(), String> {
        let made: HashSet<usize> = works.iter().flat_map(|w| w.outs.iter().map(|o| o.1)).collect();
        let small = made.iter().all(|&v| self.size(v) <= 1 << 22);
        let on_host = small && works.iter().all(|w| w.host_ok() && w.ins.iter().all(|(_, v)| made.contains(v) || self.host[*v].is_some()));
        if on_host {
            for w in &works {
                let y = w.outs[0].1;
                if self.host[y].is_none() {
                    self.host[y] = Some(Arc::new(Host { dims: self.dims(y)?, data: vec![0.0; self.size(y)], int: self.int[y] }));
                }
                let a = self.host[w.ins[0].1].clone().ok_or("an input isn't ready")?;
                let b = match w.ins.get(1) {
                    Some((_, v)) => Some(self.host[*v].clone().ok_or("an input isn't ready")?),
                    None => None,
                };
                let out = Arc::make_mut(self.host[y].as_mut().unwrap());
                host_run(w.entry, &w.params, &a.data, b.as_ref().map(|h| &h.data[..]), &mut out.data);
            }
            return Ok(());
        }
        for w in works {
            let pipe = self.m.pipe(w.module, w.entry, &w.consts);
            let mut binds = vec![];
            for (b, v) in &w.ins {
                binds.push((*b, self.card(*v)?));
            }
            for (b, buf) in w.fixed {
                binds.push((b, R::B(buf)));
            }
            for (b, v) in &w.outs {
                self.host[*v] = None;
                binds.push((*b, R::V(*v)));
            }
            let entry = format!("{}{}", w.entry, if w.module == TILED { "_tiled" } else if w.module == CONV { "_conv" } else { "" });
            self.pending.push(Pending { entry, pipe, params: w.params, groups: w.groups, binds });
        }
        Ok(())
    }

    fn step(&mut self, i: usize) -> Result<(), String> {
        let m = self.m;
        let s = &m.steps[i];
        let n = &s.node;
        let x = |k: usize| s.ins.get(k).copied().flatten();
        let first = x(0).ok_or("the step has no input")?;
        let y = s.outs[0];
        let op = n.op.as_str();
        let works = match op {
            "Conv" => vec![self.conv(i)?],
            "Identity" | "Dropout" => {
                let d = self.dims(first)?;
                return self.alias(y, first, d, self.int[first]);
            }
            "Reshape" => {
                let d = self.dims(first)?;
                let want = self.ints(x(1), "new shape")?;
                let allow_zero = n.int("allowzero", 0) == 1;
                let mut out: Vec<usize> = vec![];
                let mut infer = None;
                for (k, &w) in want.iter().enumerate() {
                    match w {
                        -1 => {
                            infer = Some(k);
                            out.push(1);
                        }
                        0 if !allow_zero => out.push(*d.get(k).ok_or("reshape copies a dim that isn't there")?),
                        w => out.push(w as usize),
                    }
                }
                if let Some(k) = infer {
                    let known: usize = out.iter().product();
                    out[k] = self.size(first).checked_div(known).unwrap_or(0);
                }
                return self.alias(y, first, out, self.int[first]);
            }
            "Flatten" => {
                let d = self.dims(first)?;
                let ax = axis(n.int("axis", 1), d.len() + 1)?;
                return self.alias(y, first, vec![d[..ax].iter().product(), d[ax..].iter().product()], self.int[first]);
            }
            "Squeeze" => {
                let d = self.dims(first)?;
                let axes = match x(1) {
                    Some(_) => self.ints(x(1), "axes")?,
                    None => n.ints("axes").map(|a| a.to_vec()).unwrap_or_default(),
                };
                let axes: Vec<usize> = axes.iter().map(|&a| axis(a, d.len())).collect::<Result<_, _>>()?;
                let out = d.iter().enumerate().filter(|(k, w)| if axes.is_empty() { **w != 1 } else { !axes.contains(k) }).map(|(_, w)| *w).collect();
                return self.alias(y, first, out, self.int[first]);
            }
            "Unsqueeze" => {
                let d = self.dims(first)?;
                let axes = match x(1) {
                    Some(_) => self.ints(x(1), "axes")?,
                    None => n.ints("axes").map(|a| a.to_vec()).unwrap_or_default(),
                };
                let rank = d.len() + axes.len();
                let mut axes: Vec<usize> = axes.iter().map(|&a| axis(a, rank)).collect::<Result<_, _>>()?;
                axes.sort();
                let mut out = d.clone();
                for a in axes {
                    out.insert(a.min(out.len()), 1);
                }
                return self.alias(y, first, out, self.int[first]);
            }
            "Shape" => {
                let d = self.dims(first)?;
                let r = d.len() as i64;
                let clampi = |v: i64| (if v < 0 { v + r } else { v }).clamp(0, r) as usize;
                let (from, to) = (clampi(n.int("start", 0)), clampi(n.int("end", r)));
                let data: Vec<f32> = d[from..to.max(from)].iter().map(|&v| v as f32).collect();
                self.host[y] = Some(Arc::new(Host { dims: vec![data.len()], data, int: true }));
                self.shape[y] = Some(vec![to.saturating_sub(from)]);
                self.int[y] = true;
                return Ok(());
            }
            "ConstantOfShape" => {
                let d: Vec<usize> = self.ints(x(0), "shape")?.iter().map(|&v| v as usize).collect();
                let (v, int) = match n.attrs.get("value") {
                    Some(Attr::Tensor(t)) => (t.data.first().copied().unwrap_or(0.0), t.int),
                    _ => (0.0, false),
                };
                let len = d.iter().product();
                self.shape[y] = Some(d.clone());
                self.int[y] = int;
                self.host[y] = Some(Arc::new(Host { dims: d, data: vec![v; len], int }));
                return Ok(());
            }
            "Range" => {
                let (a, b, c) = (self.need(x(0), "start")?, self.need(x(1), "limit")?, self.need(x(2), "step")?);
                let (a0, b0, c0) = (a.data[0] as f64, b.data[0] as f64, c.data[0] as f64);
                let len = ((b0 - a0) / c0).ceil().max(0.0) as usize;
                let data: Vec<f32> = (0..len).map(|k| (a0 + k as f64 * c0) as f32).collect();
                self.shape[y] = Some(vec![len]);
                self.int[y] = a.int;
                self.host[y] = Some(Arc::new(Host { dims: vec![len], data, int: a.int }));
                return Ok(());
            }
            "Cast" => {
                let to = n.int("to", 1);
                let int_to = matches!(to, 2..=7 | 9 | 12 | 13);
                let d = self.dims(first)?;
                if to == 9 {
                    vec![self.unary(11, first, y, 0.0, 0.0, true)?]
                } else if int_to && !self.int[first] {
                    vec![self.unary(10, first, y, 0.0, 0.0, true)?]
                } else {
                    return self.alias(y, first, d, int_to);
                }
            }
            "Relu" | "Sigmoid" | "Erf" | "Sqrt" | "Log" | "Sign" | "Not" | "Exp" | "Tanh" | "Neg" | "Abs" | "Floor" | "Ceil" | "Reciprocal" | "HardSwish" => {
                let code = match op {
                    "Relu" => 1,
                    "Sigmoid" => 2,
                    "Erf" => 3,
                    "Sqrt" => 4,
                    "Log" => 6,
                    "Sign" => 7,
                    "Not" => 8,
                    "Exp" => 12,
                    "Tanh" => 13,
                    "Neg" => 14,
                    "Abs" => 15,
                    "Floor" => 16,
                    "Ceil" => 17,
                    "Reciprocal" => 18,
                    _ => 19,
                };
                let int = matches!(op, "Not") || (self.int[first] && matches!(op, "Sign" | "Neg" | "Abs" | "Relu"));
                vec![self.unary(code, first, y, 0.0, 0.0, int)?]
            }
            "HardSigmoid" => vec![self.unary(5, first, y, n.float("alpha").unwrap_or(0.2), n.float("beta").unwrap_or(0.5), false)?],
            "Clip" => {
                let bound = |k: usize, attr: &str, default: f32| -> Result<f32, String> {
                    match x(k) {
                        Some(_) => Ok(self.need(x(k), "limit")?.data[0]),
                        None => Ok(n.float(attr).unwrap_or(default)),
                    }
                };
                let (lo, hi) = (bound(1, "min", f32::MIN)?, bound(2, "max", f32::MAX)?);
                vec![self.unary(9, first, y, lo, hi, self.int[first])?]
            }
            "Add" | "Sub" | "Mul" | "Div" | "Pow" | "Equal" | "And" | "Or" | "Mod" | "Max" | "Min" | "PRelu" | "Greater" | "Less" => {
                let b = x(1).ok_or("a second input is needed")?;
                if s.ins.len() > 2 {
                    return Err(format!("{op} of {} inputs isn't supported", s.ins.len()));
                }
                let int_in = self.int[first];
                let code = match op {
                    "Add" => 0,
                    "Sub" => 1,
                    "Mul" => 2,
                    "Div" if int_in => 15,
                    "Div" => 3,
                    "Pow" => 4,
                    "Equal" => 5,
                    "And" => 6,
                    "Mod" if n.int("fmod", 0) == 1 => 8,
                    "Mod" => 7,
                    "Max" => 9,
                    "Min" => 10,
                    "PRelu" => 11,
                    "Greater" => 12,
                    "Less" => 13,
                    _ => 14,
                };
                let int = matches!(op, "Equal" | "And" | "Or" | "Greater" | "Less") || (int_in && !matches!(op, "Pow"));
                vec![self.binary(code, first, b, y, int)?]
            }
            "BatchNormalization" => {
                let d = self.dims(first)?;
                let (sc, bi, mean, var) = (self.need(x(1), "scale")?, self.need(x(2), "bias")?, self.need(x(3), "mean")?, self.need(x(4), "variance")?);
                let eps = n.float("epsilon").unwrap_or(1e-5);
                let c = d.get(1).copied().ok_or("batch normalisation needs channels")?;
                let mul: Vec<f32> = (0..c).map(|k| sc.data[k] / (var.data[k] + eps).sqrt()).collect();
                let add: Vec<f32> = (0..c).map(|k| bi.data[k] - mean.data[k] * mul[k]).collect();
                let mut cd = vec![c];
                cd.resize(d.len() - 1, 1);
                let mv = self.constant(Host { dims: cd.clone(), data: mul, int: false });
                let av = self.constant(Host { dims: cd, data: add, int: false });
                let t = self.temp();
                vec![self.binary(2, first, mv, t, false)?, self.binary(0, t, av, y, false)?]
            }
            "MatMul" | "Gemm" => vec![self.matmul(i)?],
            "Softmax" => {
                let d = self.dims(first)?;
                let ax = axis(n.int("axis", -1), d.len())?;
                let (outer, red, inner) = (d[..ax].iter().product::<usize>(), d[ax], d[ax + 1..].iter().product::<usize>());
                self.made(y, d, false);
                if inner == 1 && red >= 64 {
                    vec![Work::rows("softmax_rows", vec![outer as u32, red as u32], outer, vec![(1, first)], vec![(3, y)])]
                } else {
                    vec![Work::ops("softmax", vec![(outer * inner) as u32, red as u32, inner as u32], outer * inner, vec![(1, first)], vec![(3, y)])]
                }
            }
            "LayerNormalization" => {
                let d = self.dims(first)?;
                let ax = axis(n.int("axis", -1), d.len())?;
                let (rows, len) = (d[..ax].iter().product::<usize>(), d[ax..].iter().product::<usize>());
                let scale = x(1).ok_or("the scale is missing")?;
                let eps = n.float("epsilon").unwrap_or(1e-5);
                let mut ins = vec![(1, first), (2, scale)];
                if let Some(b) = x(2) {
                    ins.push((4, b));
                }
                let has_bias = u32::from(x(2).is_some());
                self.made(y, d, false);
                let mut w = Work::ops("layer_norm", vec![rows as u32, len as u32, eps.to_bits(), has_bias], rows, ins, vec![(3, y)]);
                if has_bias == 0 {
                    w.fixed.push((4, m.dummy.clone()));
                }
                vec![w]
            }
            "ReduceMean" | "ReduceSum" | "ReduceMax" | "ReduceMin" => {
                let d = self.dims(first)?;
                let axes = match x(1) {
                    Some(_) => self.ints(x(1), "axes")?,
                    None => n.ints("axes").map(|a| a.to_vec()).unwrap_or_default(),
                };
                let keep = n.int("keepdims", 1) == 1;
                if axes.is_empty() && n.int("noop_with_empty_axes", 0) == 1 {
                    return self.alias(y, first, d, self.int[first]);
                }
                let mut axes: Vec<usize> = if axes.is_empty() { (0..d.len()).collect() } else { axes.iter().map(|&a| axis(a, d.len())).collect::<Result<_, _>>()? };
                axes.sort();
                axes.dedup();
                let (a0, a1) = (axes[0], *axes.last().unwrap());
                if a1 - a0 + 1 != axes.len() {
                    return Err(format!("reducing over separate axes {axes:?} isn't supported"));
                }
                let (outer, red, inner) = (d[..a0].iter().product::<usize>(), d[a0..=a1].iter().product::<usize>(), d[a1 + 1..].iter().product::<usize>());
                let code = match op {
                    "ReduceSum" => 0,
                    "ReduceMean" => 1,
                    "ReduceMax" => 2,
                    _ => 3,
                };
                let out: Vec<usize> = d.iter().enumerate().filter_map(|(k, &w)| if axes.contains(&k) { keep.then_some(1) } else { Some(w) }).collect();
                self.made(y, out, self.int[first] && code != 1);
                if inner == 1 && red >= 64 {
                    return self.execute(vec![Work::rows("reduce_rows", vec![outer as u32, red as u32, 0, code], outer, vec![(1, first)], vec![(3, y)])]);
                }
                vec![Work::ops("reduce", vec![(outer * inner) as u32, red as u32, inner as u32, code], outer * inner, vec![(1, first)], vec![(3, y)])]
            }
            "MaxPool" | "AveragePool" | "GlobalAveragePool" | "GlobalMaxPool" => {
                if s.outs.len() > 1 && m.steps.iter().any(|t| t.ins.contains(&Some(s.outs[1]))) {
                    return Err("the pooling positions aren't supported".into());
                }
                let d = self.dims(first)?;
                let [nb, c, h, w] = d[..] else { return Err(format!("pooling {d:?} (only pictures are supported)")) };
                let global = op.starts_with("Global");
                let k = if global { [h, w] } else { two(n, "kernel_shape", 0)? };
                let (st, dl) = if global { ([1, 1], [1, 1]) } else { (two(n, "strides", 1)?, two(n, "dilations", 1)?) };
                let pads = if global { [0; 4] } else { pads2(n, [h, w], k, st, dl)? };
                let ceil = n.int("ceil_mode", 0) == 1;
                let oh = out_size(h, pads[0], pads[2], k[0], st[0], dl[0], ceil)?;
                let ow = out_size(w, pads[1], pads[3], k[1], st[1], dl[1], ceil)?;
                let total = nb * c * oh * ow;
                let avg = u32::from(op.contains("Average"));
                let params = vec![
                    total as u32, h as u32, w as u32, oh as u32, ow as u32, k[0] as u32, k[1] as u32, st[0] as u32, st[1] as u32,
                    pads[0] as u32, pads[1] as u32, dl[0] as u32, dl[1] as u32, avg, n.int("count_include_pad", 0) as u32,
                ];
                self.made(y, vec![nb, c, oh, ow], false);
                vec![Work::ops("pool", params, total, vec![(1, first)], vec![(3, y)])]
            }
            "Resize" | "Upsample" => {
                let d = self.dims(first)?;
                if n.text("mode").as_deref().unwrap_or("nearest") != "nearest" {
                    return Err("only nearest-neighbour resizing is supported".into());
                }
                let old = op == "Upsample" || s.ins.len() == 2;
                let (sizes, scales) = if old { (None, x(1)) } else { (x(3), x(2)) };
                let r = d.len();
                let (out, sc): (Vec<usize>, Vec<f32>) = match sizes {
                    Some(_) if self.size(sizes.unwrap()) > 0 => {
                        let o: Vec<usize> = self.ints(sizes, "new size")?.iter().map(|&v| v as usize).collect();
                        let sc = o.iter().zip(&d).map(|(&a, &b)| a as f32 / b as f32).collect();
                        (o, sc)
                    }
                    _ => {
                        let sc = match scales {
                            Some(_) => self.need(scales, "scales")?.data.clone(),
                            None => n.attrs.get("scales").and_then(|a| if let Attr::Floats(f) = a { Some(f.clone()) } else { None }).ok_or("the scales are missing")?,
                        };
                        ((0..r).map(|k| (d[k] as f32 * sc[k]).floor() as usize).collect(), sc)
                    }
                };
                if r != 4 || out[..2] != d[..2] {
                    return Err(format!("resizing {d:?} to {out:?} (only the picture's height and width may change)"));
                }
                let mode = match n.text("coordinate_transformation_mode").as_deref() {
                    _ if old => 0,
                    Some("asymmetric") => 0,
                    Some("align_corners") => 2,
                    Some("pytorch_half_pixel") => 3,
                    Some("half_pixel") | None => 1,
                    Some(o) => return Err(format!("the coordinate mode {o} isn't supported")),
                };
                let round = match n.text("nearest_mode").as_deref() {
                    _ if old => 0,
                    Some("floor") => 0,
                    Some("round_prefer_ceil") => 2,
                    Some("ceil") => 3,
                    _ => 1,
                };
                let total = out.iter().product();
                let params = vec![total as u32, d[2] as u32, d[3] as u32, out[2] as u32, out[3] as u32, sc[2].to_bits(), sc[3].to_bits(), mode, round];
                self.made(y, out, self.int[first]);
                vec![Work::ops("resize", params, total, vec![(1, first)], vec![(3, y)])]
            }
            "GridSample" => {
                let d = self.dims(first)?;
                let grid = x(1).ok_or("the grid is missing")?;
                let gd = self.dims(grid)?;
                let ([nb, c, h, w], [gn, oh, ow, 2]) = (&d[..], &gd[..]) else { return Err(format!("sampling {d:?} at {gd:?}")) };
                let (nb, c, h, w, gn, oh, ow) = (*nb, *c, *h, *w, *gn, *oh, *ow);
                if gn != nb || !matches!(n.text("mode").as_deref(), Some("bilinear" | "linear") | None) || !matches!(n.text("padding_mode").as_deref(), Some("zeros") | None) {
                    return Err("only bilinear sampling with zeros outside is supported".into());
                }
                let total = nb * c * oh * ow;
                self.made(y, vec![nb, c, oh, ow], false);
                vec![Work::ops("grid_sample", vec![total as u32, c as u32, h as u32, w as u32, oh as u32, ow as u32, n.int("align_corners", 0) as u32], total, vec![(1, first), (2, grid)], vec![(3, y)])]
            }
            "TopK" => {
                let d = self.dims(first)?;
                let k = self.ints(x(1), "count")?[0] as usize;
                let ax = axis(n.int("axis", -1), d.len())?;
                if ax + 1 != d.len() {
                    return Err("only the last axis is supported".into());
                }
                let len = d[ax];
                let mut out = d.clone();
                out[ax] = k.min(len);
                let idx = *s.outs.get(1).ok_or("the positions output is missing")?;
                let total = self.size(first);
                self.made(y, out.clone(), self.int[first]);
                self.made(idx, out, true);
                vec![Work::ops("topk", vec![total as u32, len as u32, k.min(len) as u32, n.int("largest", 1) as u32], total, vec![(1, first)], vec![(3, y), (5, idx)])]
            }
            "Gather" => {
                let d = self.dims(first)?;
                let idx = x(1).ok_or("the positions are missing")?;
                let di = self.dims(idx)?;
                let ax = axis(n.int("axis", 0), d.len())?;
                let mut out = d[..ax].to_vec();
                out.extend(&di);
                out.extend(&d[ax + 1..]);
                let total = out.iter().product();
                let (nidx, inner) = (di.iter().product::<usize>(), d[ax + 1..].iter().product::<usize>());
                self.made(y, out, self.int[first]);
                vec![Work::ops("gather", vec![total as u32, nidx as u32, inner as u32, d[ax] as u32], total, vec![(1, first), (2, idx)], vec![(3, y)])]
            }
            "GatherElements" => {
                let d = self.dims(first)?;
                let idx = x(1).ok_or("the positions are missing")?;
                let di = self.dims(idx)?;
                let ax = axis(n.int("axis", 0), d.len())?;
                let total = di.iter().product();
                let mut params = vec![total as u32, (ax + 6 - d.len()) as u32];
                params.extend(pad6(&di, 1)?);
                params.extend(pad6(&strides(&d), 0)?);
                params.push(d[ax] as u32);
                self.made(y, di, self.int[first]);
                vec![Work::ops("gather_elements", params, total, vec![(1, first), (2, idx)], vec![(3, y)])]
            }
            "Concat" => {
                let parts: Vec<usize> = s.ins.iter().flatten().copied().collect();
                let d0 = self.dims(parts[0])?;
                let ax = axis(n.int("axis", 0), d0.len())?;
                let mut out = d0.clone();
                out[ax] = 0;
                for &v in &parts {
                    let d = self.dims(v)?;
                    if d.len() != out.len() || d.iter().enumerate().any(|(k, &w)| k != ax && w != out[k]) {
                        return Err(format!("joining {d:?} onto {d0:?}"));
                    }
                    out[ax] += d[ax];
                }
                let int = self.int[parts[0]];
                self.made(y, out.clone(), int);
                let so = strides(&out);
                let mut at = 0;
                let mut works = vec![];
                for v in parts {
                    let d = self.dims(v)?;
                    if d.iter().product::<usize>() > 0 {
                        let sa: Vec<i64> = strides(&d).iter().map(|&v| v as i64).collect();
                        works.push(self.copy(v, y, &d, &sa, 0, &so, at * so[ax], &[])?);
                    }
                    at += d[ax];
                }
                works
            }
            "Split" => {
                let d = self.dims(first)?;
                let ax = axis(n.int("axis", 0), d.len())?;
                let parts = s.outs.len();
                let sizes: Vec<usize> = match x(1) {
                    Some(_) => self.ints(x(1), "split sizes")?.iter().map(|&v| v as usize).collect(),
                    None => match n.ints("split") {
                        Some(sp) => sp.iter().map(|&v| v as usize).collect(),
                        None => {
                            let each = d[ax].div_ceil(parts);
                            (0..parts).map(|k| each.min(d[ax].saturating_sub(k * each))).collect()
                        }
                    },
                };
                let sa: Vec<i64> = strides(&d).iter().map(|&v| v as i64).collect();
                let mut at = 0;
                let mut works = vec![];
                for (k, &out_v) in s.outs.iter().enumerate() {
                    let mut od = d.clone();
                    od[ax] = sizes[k];
                    self.made(out_v, od.clone(), self.int[first]);
                    let so = strides(&od);
                    works.push(self.copy(first, out_v, &od, &sa, (at * strides(&d)[ax]) as i64, &so, 0, &[])?);
                    at += sizes[k];
                }
                works
            }
            "Slice" => {
                let d = self.dims(first)?;
                let (starts, ends, axes, steps) = if x(1).is_some() {
                    let st = self.ints(x(1), "slice starts")?;
                    let en = self.ints(x(2), "slice ends")?;
                    let ax = if x(3).is_some() { self.ints(x(3), "slice axes")? } else { (0..st.len() as i64).collect() };
                    let sp = if x(4).is_some() { self.ints(x(4), "slice steps")? } else { vec![1; st.len()] };
                    (st, en, ax, sp)
                } else {
                    let st = n.ints("starts").ok_or("the slice starts are missing")?.to_vec();
                    let en = n.ints("ends").ok_or("the slice ends are missing")?.to_vec();
                    let ax = n.ints("axes").map(|a| a.to_vec()).unwrap_or_else(|| (0..st.len() as i64).collect());
                    (st.clone(), en, ax, vec![1; st.len()])
                };
                let ds = strides(&d);
                let mut out = d.clone();
                let mut sa: Vec<i64> = ds.iter().map(|&v| v as i64).collect();
                let mut a_off = 0i64;
                for k in 0..starts.len() {
                    let a = axis(axes[k], d.len())?;
                    let dim = d[a] as i64;
                    let step = steps[k];
                    if step == 0 {
                        return Err("a slice step of 0".into());
                    }
                    let fix = |v: i64| if v < 0 { v + dim } else { v };
                    let (b, e) = if step > 0 { (fix(starts[k]).clamp(0, dim), fix(ends[k]).clamp(0, dim)) } else { (fix(starts[k]).clamp(0, dim - 1), fix(ends[k]).clamp(-1, dim - 1)) };
                    let len = if step > 0 { ((e - b).max(0) + step - 1) / step } else { ((b - e).max(0) - step - 1) / -step };
                    out[a] = len as usize;
                    a_off += b * ds[a] as i64;
                    sa[a] = ds[a] as i64 * step;
                }
                self.made(y, out.clone(), self.int[first]);
                if out.iter().product::<usize>() == 0 {
                    return Ok(());
                }
                vec![self.copy(first, y, &out, &sa, a_off, &strides(&out), 0, &[])?]
            }
            "Transpose" => {
                let d = self.dims(first)?;
                let perm: Vec<usize> = match n.ints("perm") {
                    Some(p) => p.iter().map(|&v| v as usize).collect(),
                    None => (0..d.len()).rev().collect(),
                };
                let ds = strides(&d);
                let out: Vec<usize> = perm.iter().map(|&k| d[k]).collect();
                let sa: Vec<i64> = perm.iter().map(|&k| ds[k] as i64).collect();
                self.made(y, out.clone(), self.int[first]);
                vec![self.copy(first, y, &out, &sa, 0, &strides(&out), 0, &[])?]
            }
            "Tile" => {
                let d = self.dims(first)?;
                let rep = self.ints(x(1), "repeats")?;
                let out: Vec<usize> = d.iter().zip(&rep).map(|(&a, &r)| a * r as usize).collect();
                let sa: Vec<i64> = strides(&d).iter().map(|&v| v as i64).collect();
                self.made(y, out.clone(), self.int[first]);
                vec![self.copy(first, y, &out, &sa, 0, &strides(&out), 0, &d)?]
            }
            "Expand" => {
                let d = self.dims(first)?;
                let want: Vec<usize> = self.ints(x(1), "shape")?.iter().map(|&v| v as usize).collect();
                let out = broadcast(&d, &want)?;
                let sa: Vec<i64> = bstrides(&d, &out).iter().map(|&v| v as i64).collect();
                self.made(y, out.clone(), self.int[first]);
                vec![self.copy(first, y, &out, &sa, 0, &strides(&out), 0, &[])?]
            }
            "DepthToSpace" => {
                let d = self.dims(first)?;
                let b = n.int("blocksize", 0) as usize;
                let [nb, c, h, w] = d[..] else { return Err(format!("rearranging {d:?}")) };
                if b == 0 || c % (b * b) != 0 {
                    return Err(format!("{c} channels don't split into {b}x{b} blocks"));
                }
                let out = vec![nb, c / (b * b), h * b, w * b];
                let total = out.iter().product();
                let dcr = u32::from(n.text("mode").as_deref() != Some("CRD"));
                let params = vec![total as u32, out[1] as u32, out[2] as u32, out[3] as u32, b as u32, dcr];
                self.made(y, out, false);
                vec![Work::ops("depth_to_space", params, total, vec![(1, first)], vec![(3, y)])]
            }
            other => return Err(format!("the step {other} isn't supported yet")),
        };
        self.execute(works)
    }

    fn conv(&mut self, i: usize) -> Result<Work, String> {
        let m = self.m;
        let s = &m.steps[i];
        let n = &s.node;
        let c = &m.convs[&i];
        let x = s.ins[0].ok_or("the picture is missing")?;
        let d = self.dims(x)?;
        let [nb, ch, h, w] = d[..] else { return Err(format!("a convolution over {d:?} (only pictures are supported)")) };
        if ch != c.cin_g * c.group {
            return Err(format!("expects {} channels and gets {ch}", c.cin_g * c.group));
        }
        let (st, dl) = (two(n, "strides", 1)?, two(n, "dilations", 1)?);
        let pads = pads2(n, [h, w], c.k, st, dl)?;
        let oh = out_size(h, pads[0], pads[2], c.k[0], st[0], dl[0], false)?;
        let ow = out_size(w, pads[1], pads[3], c.k[1], st[1], dl[1], false)?;
        self.made(c.out, vec![nb, c.cout, oh, ow], false);
        let cout4 = c.cout.div_ceil(4);
        let (code, lo, hi) = c.act.code();
        let plain = st == [1, 1] && dl == [1, 1];
        // A 1x1 filter is a matrix product; on small pictures the matrix program keeps the
        // card busier than the picture program, whose blocks would be mostly empty.
        let as_matrix = match c.act {
            Act::None => Some(0),
            Act::Relu => Some(1),
            Act::Sigmoid => Some(2),
            Act::HardSigmoid(..) => Some(5),
            Act::Clip(..) => Some(9),
            Act::PRelu => None,
        };
        if let (Some(wm), Some(act)) = (&c.plain, as_matrix)
            && plain
            && pads == [0; 4]
            && (oh * ow < 4096 || !m.fast_conv)
        {
            let hw = oh * ow;
            let mut params = vec![c.cout as u32, hw as u32, ch as u32, nb as u32, 1, 1, 1, nb as u32, 0, 0, 0, 0, 0, 0, 0, (ch * hw) as u32];
            params.extend([0, 1f32.to_bits(), 1, 1, 0, 0, 1f32.to_bits(), act, lo.to_bits(), hi.to_bits()]);
            params.resize(64, 0);
            let groups = [hw.div_ceil(16) as u32, c.cout.div_ceil(16) as u32, nb as u32];
            return Ok(Work { module: OPS, entry: "matmul", consts: vec![], params, groups, ins: vec![(2, x)], fixed: vec![(1, wm.clone()), (4, c.b.clone())], outs: vec![(3, c.out)] });
        }
        let tiled = m.fast_conv && c.group == 1 && plain && c.k[0] <= 3 && c.k[1] <= 3;
        let (module, entry, consts, groups, zg) = if tiled {
            let zg = cout4.div_ceil(4);
            (TILED, "main", vec![("KH", c.k[0] as f64), ("KW", c.k[1] as f64)], [ow.div_ceil(16) as u32, oh.div_ceil(32) as u32, (nb * zg) as u32], zg)
        } else if c.vec4 {
            (CONV, "main", vec![], [ow.div_ceil(8) as u32, oh.div_ceil(8) as u32, (nb * cout4) as u32], cout4)
        } else {
            (CONV, "single", vec![], [ow.div_ceil(8) as u32, oh.div_ceil(8) as u32, (nb * c.cout) as u32], c.cout)
        };
        let params = vec![
            ch as u32, c.cout as u32, h as u32, w as u32,
            oh as u32, ow as u32, c.k[0] as u32, c.k[1] as u32,
            pads[0] as u32, pads[1] as u32, c.cin_g as u32, (c.cout / c.group) as u32,
            code, lo.to_bits(), hi.to_bits(), cout4 as u32,
            st[0] as u32, st[1] as u32, dl[0] as u32, dl[1] as u32,
            zg as u32, 0, 0, 0,
        ];
        let slope = c.slope.clone().unwrap_or_else(|| m.dummy.clone());
        Ok(Work { module, entry, consts, params, groups, ins: vec![(1, x)], fixed: vec![(2, c.w.clone()), (3, c.b.clone()), (4, slope)], outs: vec![(5, c.out)] })
    }

    fn matmul(&mut self, i: usize) -> Result<Work, String> {
        let s = &self.m.steps[i];
        let n = &s.node;
        let gemm = n.op == "Gemm";
        let (a, b) = (s.ins[0].ok_or("an input is missing")?, s.ins.get(1).copied().flatten().ok_or("an input is missing")?);
        let (mut da, mut db) = (self.dims(a)?, self.dims(b)?);
        let (ta, tb) = (gemm && n.int("transA", 0) == 1, gemm && n.int("transB", 0) == 1);
        let (one_a, one_b) = (da.len() == 1, db.len() == 1);
        if one_a {
            da.insert(0, 1);
        }
        if one_b {
            db.push(1);
        }
        let (ra, rb) = (da.len(), db.len());
        let (mm, k) = if ta { (da[ra - 1], da[ra - 2]) } else { (da[ra - 2], da[ra - 1]) };
        let (k2, nn) = if tb { (db[rb - 1], db[rb - 2]) } else { (db[rb - 2], db[rb - 1]) };
        if k != k2 {
            return Err(format!("multiplying {da:?} by {db:?}"));
        }
        let (ba, bb) = (&da[..ra - 2], &db[..rb - 2]);
        let batch = broadcast(ba, bb)?;
        if batch.len() > 4 {
            return Err("more than four batch dims".into());
        }
        let nbatch: usize = batch.iter().product();
        let scale = |d: &[usize], unit: usize| -> Vec<usize> { bstrides(d, &batch).iter().map(|&s| s * unit).collect() };
        let (sa, sb) = (scale(ba, mm * k), scale(bb, k * nn));
        let pad4 = |v: &[usize], fill: usize| -> Vec<u32> {
            let mut o = vec![fill as u32; 4 - v.len()];
            o.extend(v.iter().map(|&x| x as u32));
            o
        };
        let mut out = batch.clone();
        if !one_a {
            out.push(mm);
        }
        if !one_b {
            out.push(nn);
        }
        let mut params = vec![mm as u32, nn as u32, k as u32, nbatch as u32];
        params.extend(pad4(&batch, 1));
        params.extend(pad4(&sa, 0));
        params.extend(pad4(&sb, 0));
        let alpha = if gemm { n.float("alpha").unwrap_or(1.0) } else { 1.0 };
        let beta = if gemm { n.float("beta").unwrap_or(1.0) } else { 1.0 };
        let mut ins = vec![(1, a), (2, b)];
        let (mut has_c, mut c_sm, mut c_sn) = (0, 0, 0);
        if let Some(cv) = s.ins.get(2).copied().flatten() {
            let dc = self.dims(cv)?;
            let full = broadcast(&dc, &[mm, nn])?;
            if full != [mm, nn] {
                return Err(format!("adding {dc:?} to a {mm}x{nn} product"));
            }
            let st = bstrides(&dc, &[mm, nn]);
            (has_c, c_sm, c_sn) = (1, st[0], st[1]);
            ins.push((4, cv));
        }
        params.extend([u32::from(tb), alpha.to_bits(), has_c, c_sm as u32, c_sn as u32, u32::from(ta), beta.to_bits()]);
        params.resize(64, 0);
        let y = s.outs[0];
        self.made(y, out, false);
        let groups = [nn.div_ceil(16) as u32, mm.div_ceil(16) as u32, nbatch as u32];
        let fixed = if has_c == 0 { vec![(4, self.m.dummy.clone())] } else { vec![] };
        Ok(Work { module: OPS, entry: "matmul", consts: vec![], params, groups, ins, fixed, outs: vec![(3, y)] })
    }

    /// Gives every card value a piece of memory (reused once a value is read for the last
    /// time), and turns the queued programs into card steps.
    fn finish(mut self, pix_in: Option<wgpu::Buffer>, pix_out: Option<(wgpu::Buffer, Vec<usize>)>) -> Result<Plan, String> {
        let m = self.m;
        let mut keep = HashSet::new();
        for &o in &m.outputs {
            if self.host[o].is_none() {
                keep.insert(self.root[o]);
            }
        }
        let nv = self.shape.len();
        let mut last = vec![None; nv];
        for (i, s) in self.pending.iter().enumerate() {
            for (_, r) in &s.binds {
                if let R::V(v) = r {
                    last[*v] = Some(i);
                }
            }
        }
        let mut slot = vec![usize::MAX; nv];
        let mut sizes: Vec<usize> = vec![];
        let mut free: Vec<usize> = vec![];
        let take = |bytes: usize, free: &mut Vec<usize>, sizes: &mut Vec<usize>| -> usize {
            // The smallest free piece that's big enough, else a new one.
            if let Some(k) = free.iter().enumerate().filter(|(_, s)| sizes[**s] >= bytes).min_by_key(|(_, s)| sizes[**s]).map(|(k, _)| k) {
                return free.swap_remove(k);
            }
            sizes.push(bytes);
            sizes.len() - 1
        };
        let bytes = |v: usize| self.size(v).max(1) * 4;
        for &v in &m.inputs {
            slot[v] = take(bytes(v), &mut free, &mut sizes);
        }
        let mut freed = vec![false; nv];
        for (i, s) in self.pending.iter().enumerate() {
            for (_, r) in &s.binds {
                if let R::V(v) = r
                    && slot[*v] == usize::MAX
                {
                    slot[*v] = take(bytes(*v), &mut free, &mut sizes);
                }
            }
            for (_, r) in &s.binds {
                if let R::V(v) = r
                    && last[*v] == Some(i)
                    && !keep.contains(v)
                    && !freed[*v]
                {
                    freed[*v] = true;
                    free.push(slot[*v]);
                }
            }
        }
        let buffers: Vec<wgpu::Buffer> = sizes
            .iter()
            .map(|&s| {
                m.device.create_buffer(&wgpu::BufferDescriptor {
                    label: None,
                    size: s as u64,
                    usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::COPY_SRC,
                    mapped_at_creation: false,
                })
            })
            .collect();
        let mut steps = vec![];
        for s in std::mem::take(&mut self.pending) {
            let uniform = m.device.create_buffer_init(&wgpu::util::BufferInitDescriptor { label: None, contents: bytemuck::cast_slice(&s.params), usage: wgpu::BufferUsages::UNIFORM });
            let mut entries = vec![wgpu::BindGroupEntry { binding: 0, resource: uniform.as_entire_binding() }];
            for (b, r) in &s.binds {
                let buf = match r {
                    R::V(v) => &buffers[slot[*v]],
                    R::B(b) => b,
                };
                entries.push(wgpu::BindGroupEntry { binding: *b, resource: buf.as_entire_binding() });
            }
            let bind = m.device.create_bind_group(&wgpu::BindGroupDescriptor { label: None, layout: &s.pipe.get_bind_group_layout(0), entries: &entries });
            steps.push(CardStep { entry: s.entry, pipe: s.pipe, bind, groups: s.groups });
        }
        let mut outputs = vec![];
        let mut at = 0u64;
        match pix_out {
            Some((buf, shape)) => {
                let bytes = buf.size();
                outputs.push(Output { from: buf, at: 0, bytes, shape, int: false });
                at = bytes;
            }
            None => {
                for &o in &m.outputs {
                    let shape = self.dims(o)?;
                    let bytes = (self.size(o) * 4) as u64;
                    let from = match &self.host[o] {
                        Some(h) => m.device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                            label: None,
                            contents: bytemuck::cast_slice(if h.data.is_empty() { &[0f32][..] } else { &h.data }),
                            usage: wgpu::BufferUsages::COPY_SRC,
                        }),
                        None => buffers[slot[self.root[o]]].clone(),
                    };
                    outputs.push(Output { from, at, bytes, shape, int: self.int[o] });
                    at += bytes;
                }
            }
        }
        let staging = m.device.create_buffer(&wgpu::BufferDescriptor { label: None, size: at.max(4), usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ, mapped_at_creation: false });
        let inputs = match pix_in {
            Some(b) => vec![b],
            None => m.inputs.iter().map(|&v| buffers[slot[v]].clone()).collect(),
        };
        let bytes = sizes.iter().map(|&s| s as u64).sum::<u64>() + staging.size();
        Ok(Plan { steps, inputs, outputs, staging, slots: buffers.len(), bytes })
    }
}

/// Runs one of the small programs on the processor, exactly as the card would.
#[allow(clippy::needless_range_loop)]
fn host_run(entry: &str, q: &[u32], a: &[f32], b: Option<&[f32]>, y: &mut [f32]) {
    let n = q[0] as usize;
    let qi = |k: usize| q[k] as i32;
    match entry {
        "unary" => {
            let (lo, hi) = (f32::from_bits(q[2]), f32::from_bits(q[3]));
            for i in 0..n {
                y[i] = unary_f(q[1], a[i], lo, hi);
            }
        }
        "binary" => {
            let b = b.unwrap();
            for i in 0..n {
                let (mut rest, mut oa, mut ob) = (i, 0usize, 0usize);
                for k in (0..6).rev() {
                    let d = q[2 + k] as usize;
                    let c = rest % d;
                    rest /= d;
                    oa += c * q[8 + k] as usize;
                    ob += c * q[14 + k] as usize;
                }
                y[i] = binary_f(q[1], a[oa], b[ob]);
            }
        }
        "copy" => {
            for i in 0..n {
                let (mut rest, mut oa, mut oy) = (i, qi(1) as i64, q[2] as usize);
                for k in (0..6).rev() {
                    let d = q[3 + k] as usize;
                    let c = rest % d;
                    rest /= d;
                    let m = q[21 + k] as usize;
                    let ca = if m > 0 { c % m } else { c };
                    oa += ca as i64 * qi(9 + k) as i64;
                    oy += c * q[15 + k] as usize;
                }
                y[oy] = a[oa as usize];
            }
        }
        "gather" => {
            let b = b.unwrap();
            let (nidx, inner, dax) = (q[1] as usize, q[2] as usize, q[3] as i64);
            for i in 0..n {
                let r = i % inner;
                let j = (i / inner) % nidx;
                let o = i / (inner * nidx);
                let mut k = b[j] as i64;
                if k < 0 {
                    k += dax;
                }
                y[i] = a[(o * dax as usize + k as usize) * inner + r];
            }
        }
        _ => unreachable!("{entry} runs on the card only"),
    }
}

fn unary_f(op: u32, v: f32, lo: f32, hi: f32) -> f32 {
    match op {
        1 => v.max(0.0),
        2 => 1.0 / (1.0 + (-v).exp()),
        3 => erf(v),
        4 => v.sqrt(),
        5 => (lo * v + hi).clamp(0.0, 1.0),
        6 => v.ln(),
        7 => {
            if v > 0.0 {
                1.0
            } else if v < 0.0 {
                -1.0
            } else {
                0.0
            }
        }
        8 => f32::from(v == 0.0),
        9 => v.max(lo).min(hi),
        10 => v.trunc(),
        11 => f32::from(v != 0.0),
        12 => v.exp(),
        13 => v.tanh(),
        14 => -v,
        15 => v.abs(),
        16 => v.floor(),
        17 => v.ceil(),
        18 => 1.0 / v,
        19 => v * (v / 6.0 + 0.5).clamp(0.0, 1.0),
        _ => v,
    }
}

#[allow(clippy::excessive_precision)]
fn erf(x: f32) -> f32 {
    let z = x.abs();
    let t = 1.0 / (1.0 + 0.3275911 * z);
    let poly = t * (0.254829592 + t * (-0.284496736 + t * (1.421413741 + t * (-1.453152027 + t * 1.061405429))));
    x.signum() * (1.0 - poly * (-z * z).exp())
}

fn binary_f(op: u32, x: f32, z: f32) -> f32 {
    let idiv = |x: f32, z: f32| (x as i64 / z as i64) as f32;
    match op {
        0 => x + z,
        1 => x - z,
        2 => x * z,
        3 => x / z,
        4 => {
            if z == 2.0 {
                x * x
            } else {
                x.powf(z)
            }
        }
        5 => f32::from(x == z),
        6 => f32::from(x != 0.0 && z != 0.0),
        7 => {
            // The remainder takes the divisor's sign.
            let r = x as i64 % z as i64;
            (if r != 0 && (r < 0) != (z < 0.0) { r + z as i64 } else { r }) as f32
        }
        8 => (x as i64 % z as i64) as f32,
        9 => x.max(z),
        10 => x.min(z),
        11 => {
            if x >= 0.0 {
                x
            } else {
                x * z
            }
        }
        12 => f32::from(x > z),
        13 => f32::from(x < z),
        14 => f32::from(x != 0.0 || z != 0.0),
        15 => idiv(x, z),
        _ => x,
    }
}

/// Where along `rank` dims a possibly negative axis falls.
fn axis(a: i64, rank: usize) -> Result<usize, String> {
    let r = rank as i64;
    let v = if a < 0 { a + r } else { a };
    if v < 0 || v >= r.max(1) {
        return Err(format!("axis {a} of {rank} dims"));
    }
    Ok(v as usize)
}

fn strides(d: &[usize]) -> Vec<usize> {
    let mut s = vec![1; d.len()];
    for k in (0..d.len().saturating_sub(1)).rev() {
        s[k] = s[k + 1] * d[k + 1];
    }
    s
}

/// The shape two shapes broadcast to.
fn broadcast(a: &[usize], b: &[usize]) -> Result<Vec<usize>, String> {
    let r = a.len().max(b.len());
    let at = |d: &[usize], k: usize| if k + d.len() >= r { d[k + d.len() - r] } else { 1 };
    (0..r)
        .map(|k| match (at(a, k), at(b, k)) {
            (x, y) if x == y => Ok(x),
            (1, y) => Ok(y),
            (x, 1) => Ok(x),
            _ => Err(format!("{a:?} and {b:?} don't broadcast")),
        })
        .collect()
}

/// The strides of `d` when read as the broadcast shape `to` (0 where it repeats).
fn bstrides(d: &[usize], to: &[usize]) -> Vec<usize> {
    let s = strides(d);
    let off = to.len() - d.len();
    (0..to.len()).map(|k| if k < off || d[k - off] == 1 { 0 } else { s[k - off] }).collect()
}

/// Six numbers, padded at the front.
fn pad6(v: &[usize], fill: usize) -> Result<Vec<u32>, String> {
    if v.len() > 6 {
        return Err(format!("{} dims (up to six are supported)", v.len()));
    }
    let mut o = vec![fill as u32; 6 - v.len()];
    o.extend(v.iter().map(|&x| x as u32));
    Ok(o)
}

/// Workgroups of 256 for n numbers, over two dimensions when there are many.
fn spread(n: usize) -> [u32; 3] {
    let groups = n.div_ceil(256) as u32;
    let x = groups.min(65535);
    [x.max(1), groups.div_ceil(x.max(1)).max(1), 1]
}

fn two(n: &Node, name: &str, default: usize) -> Result<[usize; 2], String> {
    match n.ints(name) {
        Some([a, b]) => Ok([*a as usize, *b as usize]),
        None if default > 0 => Ok([default; 2]),
        v => Err(format!("{name} {v:?}")),
    }
}

/// Padding [top, left, bottom, right], worked out when the model asks for "same" size.
fn pads2(n: &Node, size: [usize; 2], k: [usize; 2], s: [usize; 2], d: [usize; 2]) -> Result<[usize; 4], String> {
    match n.text("auto_pad").as_deref() {
        Some(mode @ ("SAME_UPPER" | "SAME_LOWER")) => {
            let mut p = [0; 4];
            for ax in 0..2 {
                let o = size[ax].div_ceil(s[ax]);
                let total = ((o - 1) * s[ax] + (k[ax] - 1) * d[ax] + 1).saturating_sub(size[ax]);
                let small = total / 2;
                let (b, e) = if mode == "SAME_UPPER" { (small, total - small) } else { (total - small, small) };
                p[ax] = b;
                p[ax + 2] = e;
            }
            Ok(p)
        }
        Some("VALID") => Ok([0; 4]),
        _ => match n.ints("pads") {
            None => Ok([0; 4]),
            Some([t, l, b, r]) => Ok([*t as usize, *l as usize, *b as usize, *r as usize]),
            Some(p) => Err(format!("pads {p:?}")),
        },
    }
}

fn out_size(size: usize, pb: usize, pe: usize, k: usize, s: usize, d: usize, ceil: bool) -> Result<usize, String> {
    let span = (k - 1) * d + 1;
    let total = size + pb + pe;
    if total < span {
        return Err("the picture is smaller than a filter".into());
    }
    let o = if ceil { (total - span).div_ceil(s) + 1 } else { (total - span) / s + 1 };
    // A last window that would start in the padding past the end doesn't count.
    Ok(if ceil && (o - 1) * s >= size + pb { o - 1 } else { o })
}
