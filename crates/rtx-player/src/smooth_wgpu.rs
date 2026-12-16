//! Native `wgpu` / Vulkan optical-flow motion interpolation (`Smooth Motion`),
//! porting `holo_video_gl::smooth`'s multi-scale optical flow pipeline into WGSL.

use holo_video_gl::smooth::{FrameKind, Pacer, classify, work_size};
use std::collections::VecDeque;
use std::sync::Arc;
use std::sync::atomic::{AtomicU8, Ordering};

const GATE_MAX: f32 = 0.6;
const TUNE: [f32; 4] = [20.0, 0.15, 0.4, 12.0];
const LEVELS: [(u32, bool); 4] = [(32, true), (16, false), (8, false), (4, false)];
const SLOTS: usize = 5;

const VS_WGSL: &str = r#"
struct VsOut {
    @builtin(position) pos: vec4<f32>,
    @location(0) uv: vec2<f32>,
};

@vertex
fn vs(@builtin(vertex_index) vi: u32) -> VsOut {
    let c = vec2<f32>(f32((vi << 1u) & 2u), f32(vi & 2u));
    var out: VsOut;
    out.pos = vec4<f32>(c.x * 2.0 - 1.0, 1.0 - c.y * 2.0, 0.0, 1.0);
    out.uv = c;
    return out;
}
"#;

const COPY_FS_WGSL: &str = r#"
@group(0) @binding(0) var samp: sampler;
@group(0) @binding(1) var tex: texture_2d<f32>;
@fragment
fn fs(in: VsOut) -> @location(0) vec4<f32> {
    return vec4<f32>(textureSampleLevel(tex, samp, in.uv, 0.0).rgb, 1.0);
}
"#;

const LUMA_FS_WGSL: &str = r#"
struct TexelU { texel: vec2<f32>, pad: vec2<f32> };
@group(0) @binding(0) var<uniform> u: TexelU;
@group(0) @binding(1) var samp: sampler;
@group(0) @binding(2) var tex: texture_2d<f32>;
fn luma_at(p: vec2<f32>) -> f32 {
    return dot(textureSampleLevel(tex, samp, p, 0.0).rgb, vec3<f32>(0.299, 0.587, 0.114));
}
@fragment
fn fs(in: VsOut) -> @location(0) vec4<f32> {
    let d = 0.5 * u.texel;
    let avg = 0.25 * (
        luma_at(in.uv + vec2<f32>(-d.x, -d.y)) +
        luma_at(in.uv + vec2<f32>(d.x, -d.y)) +
        luma_at(in.uv + vec2<f32>(-d.x, d.y)) +
        luma_at(in.uv + d)
    );
    return vec4<f32>(avg, 0.0, 0.0, 1.0);
}
"#;

const DOWN_FS_WGSL: &str = r#"
struct TexelU { texel: vec2<f32>, pad: vec2<f32> };
@group(0) @binding(0) var<uniform> u: TexelU;
@group(0) @binding(1) var samp: sampler;
@group(0) @binding(2) var tex: texture_2d<f32>;
@fragment
fn fs(in: VsOut) -> @location(0) vec4<f32> {
    let d = 0.5 * u.texel;
    let v = textureSampleLevel(tex, samp, in.uv + vec2<f32>(-d.x, -d.y), 0.0).r
          + textureSampleLevel(tex, samp, in.uv + vec2<f32>(d.x, -d.y), 0.0).r
          + textureSampleLevel(tex, samp, in.uv + vec2<f32>(-d.x, d.y), 0.0).r
          + textureSampleLevel(tex, samp, in.uv + d, 0.0).r;
    return vec4<f32>(0.25 * v, 0.0, 0.0, 1.0);
}
"#;

const DIFF_FS_WGSL: &str = r#"
struct DiffU { size: vec2<i32>, pad: vec2<i32> };
@group(0) @binding(0) var<uniform> u: DiffU;
@group(0) @binding(1) var t_a: texture_2d<f32>;
@group(0) @binding(2) var t_b: texture_2d<f32>;
@fragment
fn fs(in: VsOut) -> @location(0) vec4<f32> {
    let base = vec2<i32>(in.pos.xy) * 8;
    var sum = 0.0;
    var n = 0.0;
    for (var j = 0; j < 8; j++) {
        for (var i = 0; i < 8; i++) {
            let p = base + vec2<i32>(i, j);
            if (p.x < u.size.x && p.y < u.size.y) {
                sum += abs(textureLoad(t_a, p, 0).r - textureLoad(t_b, p, 0).r);
                n += 1.0;
            }
        }
    }
    return vec4<f32>(select(0.0, sum / n, n > 0.0), 0.0, 0.0, 1.0);
}
"#;

const FLOW_FS_WGSL: &str = r#"
struct FlowU {
    size: vec2<f32>,
    scale: f32,
    has_init: i32,
};
@group(0) @binding(0) var<uniform> u: FlowU;
@group(0) @binding(1) var samp: sampler;
@group(0) @binding(2) var t_a: texture_2d<f32>;
@group(0) @binding(3) var t_b: texture_2d<f32>;
@group(0) @binding(4) var t_init: texture_2d<f32>;

const RADIUS: i32 = __RADIUS__;

fn cost(
    x: vec2<f32>, d: vec2<f32>, inv: vec2<f32>,
    a0: f32, a1: f32, a2: f32, a3: f32, a4: f32, a5: f32, a6: f32, a7: f32, a8: f32
) -> f32 {
    let q = (x + d) * inv;
    let s = 2.0 * inv;
    let c = abs(a0 - textureSampleLevel(t_b, samp, q + vec2<f32>(-s.x, -s.y), 0.0).r)
          + abs(a1 - textureSampleLevel(t_b, samp, q + vec2<f32>(0.0, -s.y), 0.0).r)
          + abs(a2 - textureSampleLevel(t_b, samp, q + vec2<f32>(s.x, -s.y), 0.0).r)
          + abs(a3 - textureSampleLevel(t_b, samp, q + vec2<f32>(-s.x, 0.0), 0.0).r)
          + abs(a4 - textureSampleLevel(t_b, samp, q, 0.0).r)
          + abs(a5 - textureSampleLevel(t_b, samp, q + vec2<f32>(s.x, 0.0), 0.0).r)
          + abs(a6 - textureSampleLevel(t_b, samp, q + vec2<f32>(-s.x, s.y), 0.0).r)
          + abs(a7 - textureSampleLevel(t_b, samp, q + vec2<f32>(0.0, s.y), 0.0).r)
          + abs(a8 - textureSampleLevel(t_b, samp, q + s, 0.0).r);
    return c / 9.0 + 0.001 * length(d);
}

@fragment
fn fs(in: VsOut) -> @location(0) vec4<f32> {
    let inv = 1.0 / u.size;
    let x = in.uv * u.size;
    let s = 2.0 * inv;
    let a0 = textureSampleLevel(t_a, samp, in.uv + vec2<f32>(-s.x, -s.y), 0.0).r;
    let a1 = textureSampleLevel(t_a, samp, in.uv + vec2<f32>(0.0, -s.y), 0.0).r;
    let a2 = textureSampleLevel(t_a, samp, in.uv + vec2<f32>(s.x, -s.y), 0.0).r;
    let a3 = textureSampleLevel(t_a, samp, in.uv + vec2<f32>(-s.x, 0.0), 0.0).r;
    let a4 = textureSampleLevel(t_a, samp, in.uv, 0.0).r;
    let a5 = textureSampleLevel(t_a, samp, in.uv + vec2<f32>(s.x, 0.0), 0.0).r;
    let a6 = textureSampleLevel(t_a, samp, in.uv + vec2<f32>(-s.x, s.y), 0.0).r;
    let a7 = textureSampleLevel(t_a, samp, in.uv + vec2<f32>(0.0, s.y), 0.0).r;
    let a8 = textureSampleLevel(t_a, samp, in.uv + s, 0.0).r;

    var init = vec2<f32>(0.0, 0.0);
    if (u.has_init == 1) {
        var ic = cost(x, init, inv, a0, a1, a2, a3, a4, a5, a6, a7, a8);
        let g0 = textureSampleLevel(t_init, samp, in.uv, 0.0).rg / u.scale;
        let c0 = cost(x, g0, inv, a0, a1, a2, a3, a4, a5, a6, a7, a8) - 0.002;
        if (c0 < ic) { ic = c0; init = g0; }
        let offs = array<vec2<f32>, 4>(
            vec2<f32>(s.x, 0.0), vec2<f32>(-s.x, 0.0), vec2<f32>(0.0, s.y), vec2<f32>(0.0, -s.y)
        );
        for (var k = 0; k < 4; k++) {
            let g = textureSampleLevel(t_init, samp, in.uv + offs[k], 0.0).rg / u.scale;
            let c = cost(x, g, inv, a0, a1, a2, a3, a4, a5, a6, a7, a8);
            if (c < ic) { ic = c; init = g; }
        }
    }

    var best = 1e9;
    var bestd = init;
    for (var dy = -RADIUS; dy <= RADIUS; dy++) {
        for (var dx = -RADIUS; dx <= RADIUS; dx++) {
            let step = vec2<f32>(f32(dx), f32(dy));
            let c = cost(x, init + step, inv, a0, a1, a2, a3, a4, a5, a6, a7, a8) + 0.002 * length(step);
            if (c < best) {
                best = c;
                bestd = init + step;
            }
        }
    }

    let c0 = cost(x, bestd, inv, a0, a1, a2, a3, a4, a5, a6, a7, a8);
    let cl = cost(x, bestd - vec2<f32>(1.0, 0.0), inv, a0, a1, a2, a3, a4, a5, a6, a7, a8);
    let cr = cost(x, bestd + vec2<f32>(1.0, 0.0), inv, a0, a1, a2, a3, a4, a5, a6, a7, a8);
    let cu = cost(x, bestd - vec2<f32>(0.0, 1.0), inv, a0, a1, a2, a3, a4, a5, a6, a7, a8);
    let cd = cost(x, bestd + vec2<f32>(0.0, 1.0), inv, a0, a1, a2, a3, a4, a5, a6, a7, a8);
    let sx = cl - 2.0 * c0 + cr;
    let sy = cu - 2.0 * c0 + cd;
    let frac = vec2<f32>(
        select(0.0, clamp(0.5 * (cl - cr) / sx, -0.5, 0.5), sx > 1e-5),
        select(0.0, clamp(0.5 * (cu - cd) / sy, -0.5, 0.5), sy > 1e-5)
    );
    return vec4<f32>((bestd + frac) * u.scale, best, 1.0);
}
"#;

const MEDIAN_FS_WGSL: &str = r#"
@group(0) @binding(0) var tex: texture_2d<f32>;

fn s2(a: ptr<function, f32>, b: ptr<function, f32>) {
    let t = min(*a, *b);
    *b = max(*a, *b);
    *a = t;
}

fn med9(v0_i: f32, v1_i: f32, v2_i: f32, v3_i: f32, v4_i: f32, v5_i: f32, v6_i: f32, v7_i: f32, v8_i: f32) -> f32 {
    var v0 = v0_i; var v1 = v1_i; var v2 = v2_i;
    var v3 = v3_i; var v4 = v4_i; var v5 = v5_i;
    var v6 = v6_i; var v7 = v7_i; var v8 = v8_i;
    s2(&v1, &v2); s2(&v4, &v5); s2(&v7, &v8);
    s2(&v0, &v1); s2(&v3, &v4); s2(&v6, &v7);
    s2(&v1, &v2); s2(&v4, &v5); s2(&v7, &v8);
    s2(&v0, &v3); s2(&v5, &v8); s2(&v4, &v7);
    s2(&v3, &v6); s2(&v1, &v4); s2(&v2, &v5);
    s2(&v4, &v7); s2(&v4, &v2); s2(&v6, &v4);
    s2(&v4, &v2);
    return v4;
}

fn at_rg(c: vec2<i32>, last: vec2<i32>, dx: i32, dy: i32) -> vec2<f32> {
    return textureLoad(tex, clamp(c + vec2<i32>(dx, dy), vec2<i32>(0, 0), last), 0).rg;
}

@fragment
fn fs(in: VsOut) -> @location(0) vec4<f32> {
    let c = vec2<i32>(in.pos.xy);
    let last = vec2<i32>(textureDimensions(tex, 0)) - vec2<i32>(1, 1);
    let a = at_rg(c, last, -1, -1); let b = at_rg(c, last, 0, -1); let d = at_rg(c, last, 1, -1);
    let e = at_rg(c, last, -1, 0);  let f = at_rg(c, last, 0, 0);  let g = at_rg(c, last, 1, 0);
    let h = at_rg(c, last, -1, 1);  let k = at_rg(c, last, 0, 1);  let m = at_rg(c, last, 1, 1);
    let mx = med9(a.x, b.x, d.x, e.x, f.x, g.x, h.x, k.x, m.x);
    let my = med9(a.y, b.y, d.y, e.y, f.y, g.y, h.y, k.y, m.y);
    return vec4<f32>(mx, my, textureLoad(tex, c, 0).b, 1.0);
}
"#;

const UNSURE_FS_WGSL: &str = r#"
struct UnsureU { vsize: vec2<f32>, pad: vec2<f32> };
@group(0) @binding(0) var<uniform> u: UnsureU;
@group(0) @binding(1) var samp: sampler;
@group(0) @binding(2) var t_f: texture_2d<f32>;
@group(0) @binding(3) var t_b: texture_2d<f32>;
@fragment
fn fs(in: VsOut) -> @location(0) vec4<f32> {
    let f = textureSampleLevel(t_f, samp, in.uv, 0.0).rg;
    let back = textureSampleLevel(t_b, samp, in.uv + f / u.vsize, 0.0).rg;
    let err = length(f + back);
    let lenf = length(f);
    return vec4<f32>(smoothstep(2.0 + 0.2 * lenf, 5.0 + 0.4 * lenf, err), 0.0, 0.0, 1.0);
}
"#;

const BLOCK_FS_WGSL: &str = r#"
@group(0) @binding(0) var tex: texture_2d<f32>;
@fragment
fn fs(in: VsOut) -> @location(0) vec4<f32> {
    let size = vec2<i32>(textureDimensions(tex, 0));
    let b = vec2<i32>(in.pos.xy) * 8;
    var sum = 0.0;
    var n = 0.0;
    for (var j = 0; j < 8; j++) {
        for (var i = 0; i < 8; i++) {
            let p = b + vec2<i32>(i, j);
            if (p.x < size.x && p.y < size.y) {
                sum += textureLoad(tex, p, 0).r;
                n += 1.0;
            }
        }
    }
    return vec4<f32>(sum / max(n, 1.0), 0.0, 0.0, 1.0);
}
"#;

const GATE_FS_WGSL: &str = r#"
@group(0) @binding(0) var tex: texture_2d<f32>;
@fragment
fn fs(in: VsOut) -> @location(0) vec4<f32> {
    let size = vec2<i32>(textureDimensions(tex, 0));
    var worst = 0.0;
    var sum = 0.0;
    var bad = 0.0;
    var n = 0.0;
    for (var y = 0; y < 128; y++) {
        if (y >= size.y) { break; }
        for (var x = 0; x < 128; x++) {
            if (x >= size.x) { break; }
            let v = textureLoad(tex, vec2<i32>(x, y), 0).r;
            worst = max(worst, v);
            sum += v;
            bad += step(0.5, v);
            n += 1.0;
        }
    }
    return vec4<f32>(worst, sum / max(n, 1.0), bad / max(n, 1.0), 1.0);
}
"#;

const WARP_FS_WGSL: &str = r#"
struct WarpU {
    vsize: vec2<f32>,
    t: f32,
    gate_max: f32,
    tune: vec4<f32>,
    debug: i32,
    pad0: i32,
    pad1: i32,
    pad2: i32,
};
@group(0) @binding(0) var<uniform> u: WarpU;
@group(0) @binding(1) var samp: sampler;
@group(0) @binding(2) var t_p: texture_2d<f32>;
@group(0) @binding(3) var t_n: texture_2d<f32>;
@group(0) @binding(4) var t_f: texture_2d<f32>;
@group(0) @binding(5) var t_gate: texture_2d<f32>;

fn try_move(
    x: vec2<f32>,
    v: vec2<f32>,
    sum_c: ptr<function, vec3<f32>>,
    sum_w: ptr<function, f32>,
    best_e: ptr<function, f32>
) {
    let a = textureSampleLevel(t_p, samp, (x - u.t * v) / u.vsize, 0.0).rgb;
    let b = textureSampleLevel(t_n, samp, (x + (1.0 - u.t) * v) / u.vsize, 0.0).rgb;
    let d = abs(a - b);
    let e = d.r + d.g + d.b;
    let c = mix(a, b, u.t);
    let w = exp(-e * u.tune.x);
    *sum_c += w * c;
    *sum_w += w;
    *best_e = min(*best_e, e);
}

@fragment
fn fs(in: VsOut) -> @location(0) vec4<f32> {
    if (u.debug == 0 && textureLoad(t_gate, vec2<i32>(0, 0), 0).b > u.gate_max) {
        return vec4<f32>(textureSampleLevel(t_n, samp, in.uv, 0.0).rgb, 1.0);
    }
    let x = in.uv * u.vsize;
    let f = textureSampleLevel(t_f, samp, in.uv, 0.0).rg;
    let off = u.tune.w / u.vsize;
    var sum_c = vec3<f32>(0.0, 0.0, 0.0);
    var sum_w = 0.0;
    var best_e = 1e9;
    try_move(x, f, &sum_c, &sum_w, &best_e);
    try_move(x, vec2<f32>(0.0, 0.0), &sum_c, &sum_w, &best_e);
    try_move(x, textureSampleLevel(t_f, samp, in.uv + vec2<f32>(off.x, 0.0), 0.0).rg, &sum_c, &sum_w, &best_e);
    try_move(x, textureSampleLevel(t_f, samp, in.uv - vec2<f32>(off.x, 0.0), 0.0).rg, &sum_c, &sum_w, &best_e);
    try_move(x, textureSampleLevel(t_f, samp, in.uv + vec2<f32>(0.0, off.y), 0.0).rg, &sum_c, &sum_w, &best_e);
    try_move(x, textureSampleLevel(t_f, samp, in.uv - vec2<f32>(0.0, off.y), 0.0).rg, &sum_c, &sum_w, &best_e);
    let moved = sum_c / max(sum_w, 1e-6);
    let plain = mix(textureSampleLevel(t_p, samp, in.uv, 0.0).rgb, textureSampleLevel(t_n, samp, in.uv, 0.0).rgb, u.t);
    let unsure = smoothstep(u.tune.y, u.tune.z, best_e);
    if (u.debug == 1) { return vec4<f32>(vec3<f32>(unsure), 1.0); }
    if (u.debug == 2) { return vec4<f32>(vec2<f32>(0.5, 0.5) + f / 40.0, 0.5, 1.0); }
    return vec4<f32>(clamp(mix(moved, plain, unsure), vec3<f32>(0.0), vec3<f32>(1.0)), 1.0);
}
"#;

fn video_rate(at: &[f64]) -> Option<f64> {
    let (first, last) = (*at.first()?, *at.last()?);
    if at.len() < 24 || last - first < 1500.0 {
        return None;
    }
    let fps = (at.len() - 1) as f64 * 1000.0 / (last - first);
    let common = [24.0, 25.0, 30.0, 50.0, 60.0];
    let nearest = common.into_iter().min_by(|a, b| (fps - a).abs().total_cmp(&(fps - b).abs()))?;
    Some(if (fps / nearest - 1.0).abs() < 0.12 { nearest } else { fps.round() })
}

#[derive(Clone, Debug, Default)]
struct RateMeter {
    arrivals: VecDeque<f64>,
    seen: u32,
    fps: Option<f64>,
    other_since: Option<f64>,
}

impl RateMeter {
    fn add(&mut self, t: f64) {
        self.seen += 1;
        if self.seen <= 48 {
            return;
        }
        self.arrivals.push_back(t);
        while self.arrivals.front().is_some_and(|a| t - a > 2000.0) {
            self.arrivals.pop_front();
        }
        let Some(f) = video_rate(self.arrivals.make_contiguous()) else { return };
        match self.fps {
            None => self.fps = Some(f),
            Some(c) if c == f => self.other_since = None,
            Some(_) => {
                let since = *self.other_since.get_or_insert(t);
                if t - since >= 2000.0 {
                    self.fps = Some(f);
                    self.other_since = None;
                }
            }
        }
    }

    fn restart(&mut self) {
        self.arrivals.clear();
        self.seen = 0;
        self.other_since = None;
    }

    fn fps(&self) -> Option<f64> {
        self.fps
    }
}

fn stepped(into: f64, span: f64, frame: f64, rate: u32) -> f32 {
    let into = into.max(0.0);
    if rate == 0 {
        return (into / span).clamp(0.0, 1.0) as f32;
    }
    let frames = (span / frame).round().max(1.0);
    let steps = frames * rate as f64;
    let k = (into / (frame / rate as f64) + 1e-6).floor();
    (k / steps).clamp(0.0, 1.0) as f32
}

struct Tex2d {
    tex: wgpu::Texture,
    view: wgpu::TextureView,
    w: u32,
    h: u32,
}

impl Tex2d {
    fn new(device: &wgpu::Device, label: &str, w: u32, h: u32, format: wgpu::TextureFormat, extra: wgpu::TextureUsages) -> Self {
        let tex = device.create_texture(&wgpu::TextureDescriptor {
            label: Some(label),
            size: wgpu::Extent3d { width: w.max(1), height: h.max(1), depth_or_array_layers: 1 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING | extra,
            view_formats: &[],
        });
        let view = tex.create_view(&wgpu::TextureViewDescriptor::default());
        Self { tex, view, w: w.max(1), h: h.max(1) }
    }
}

struct Slot {
    rgba: Tex2d,
    levels: Vec<Tex2d>,
}

struct Moves {
    fwd: Tex2d,
    bwd: Tex2d,
    gate: Tex2d,
}

#[derive(Clone, Copy)]
struct Turn {
    p: usize,
    n: usize,
    moves: Option<usize>,
    start: f64,
    span: f64,
}

fn build_pipe(
    device: &wgpu::Device,
    label: &str,
    fs_wgsl: &str,
    entries: &[wgpu::BindGroupLayoutEntry],
    format: wgpu::TextureFormat,
) -> (wgpu::RenderPipeline, wgpu::BindGroupLayout) {
    let src = format!("{VS_WGSL}\n{fs_wgsl}");
    let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some(label),
        source: wgpu::ShaderSource::Wgsl(src.into()),
    });
    let bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor { label: Some(label), entries });
    let pl = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        label: Some(label),
        bind_group_layouts: &[Some(&bgl)],
        immediate_size: 0,
    });
    let pipe = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some(label),
        layout: Some(&pl),
        vertex: wgpu::VertexState {
            module: &module,
            entry_point: Some("vs"),
            buffers: &[],
            compilation_options: Default::default(),
        },
        primitive: wgpu::PrimitiveState::default(),
        depth_stencil: None,
        multisample: wgpu::MultisampleState::default(),
        fragment: Some(wgpu::FragmentState {
            module: &module,
            entry_point: Some("fs"),
            targets: &[Some(wgpu::ColorTargetState {
                format,
                blend: None,
                write_mask: wgpu::ColorWrites::ALL,
            })],
            compilation_options: Default::default(),
        }),
        multiview_mask: None,
        cache: None,
    });
    (pipe, bgl)
}

fn bgl_uniform(binding: u32) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility: wgpu::ShaderStages::FRAGMENT,
        ty: wgpu::BindingType::Buffer {
            ty: wgpu::BufferBindingType::Uniform,
            has_dynamic_offset: false,
            min_binding_size: None,
        },
        count: None,
    }
}

fn bgl_sampler(binding: u32) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility: wgpu::ShaderStages::FRAGMENT,
        ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
        count: None,
    }
}

fn bgl_tex_filter(binding: u32) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility: wgpu::ShaderStages::FRAGMENT,
        ty: wgpu::BindingType::Texture {
            sample_type: wgpu::TextureSampleType::Float { filterable: true },
            view_dimension: wgpu::TextureViewDimension::D2,
            multisampled: false,
        },
        count: None,
    }
}

fn bgl_tex_nofilter(binding: u32) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility: wgpu::ShaderStages::FRAGMENT,
        ty: wgpu::BindingType::Texture {
            sample_type: wgpu::TextureSampleType::Float { filterable: false },
            view_dimension: wgpu::TextureViewDimension::D2,
            multisampled: false,
        },
        count: None,
    }
}

fn ubuf(device: &wgpu::Device, label: &str, size: u64) -> wgpu::Buffer {
    device.create_buffer(&wgpu::BufferDescriptor {
        label: Some(label),
        size,
        usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    })
}

fn run_quad(
    encoder: &mut wgpu::CommandEncoder,
    label: &str,
    target: &wgpu::TextureView,
    pipe: &wgpu::RenderPipeline,
    bg: &wgpu::BindGroup,
) {
    let mut rp = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
        label: Some(label),
        color_attachments: &[Some(wgpu::RenderPassColorAttachment {
            view: target,
            depth_slice: None,
            resolve_target: None,
            ops: wgpu::Operations {
                load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                store: wgpu::StoreOp::Store,
            },
        })],
        depth_stencil_attachment: None,
        timestamp_writes: None,
        occlusion_query_set: None,
        multiview_mask: None,
    });
    rp.set_pipeline(pipe);
    rp.set_bind_group(0, bg, &[]);
    rp.draw(0..3, 0..1);
}

fn pack_f32x4(v: [f32; 4]) -> [u8; 16] {
    let mut out = [0u8; 16];
    for (i, x) in v.into_iter().enumerate() {
        out[i * 4..i * 4 + 4].copy_from_slice(&x.to_le_bytes());
    }
    out
}

pub struct SmoothWgpu {
    device: wgpu::Device,
    queue: wgpu::Queue,
    sampler: wgpu::Sampler,

    copy_pipe: (wgpu::RenderPipeline, wgpu::BindGroupLayout),
    luma_pipe: (wgpu::RenderPipeline, wgpu::BindGroupLayout),
    down_pipe: (wgpu::RenderPipeline, wgpu::BindGroupLayout),
    diff_pipe: (wgpu::RenderPipeline, wgpu::BindGroupLayout),
    flow_wide_pipe: (wgpu::RenderPipeline, wgpu::BindGroupLayout),
    flow_pipe: (wgpu::RenderPipeline, wgpu::BindGroupLayout),
    median_pipe: (wgpu::RenderPipeline, wgpu::BindGroupLayout),
    unsure_pipe: (wgpu::RenderPipeline, wgpu::BindGroupLayout),
    block_pipe: (wgpu::RenderPipeline, wgpu::BindGroupLayout),
    gate_pipe: (wgpu::RenderPipeline, wgpu::BindGroupLayout),
    warp_pipe: (wgpu::RenderPipeline, wgpu::BindGroupLayout),

    // Dedicated uniform buffers per pass/level so every pass inside one CommandEncoder gets unique uniforms.
    down_ubufs: [wgpu::Buffer; 5],
    diff_ubuf: wgpu::Buffer,
    flow_ubufs_fwd: [wgpu::Buffer; 4],
    flow_ubufs_bwd: [wgpu::Buffer; 4],
    unsure_ubuf: wgpu::Buffer,
    warp_ubuf: wgpu::Buffer,

    slots: Vec<Slot>,
    prev: usize,
    cur: usize,
    incoming: usize,
    drawings: usize,

    fwd: Vec<Tex2d>,
    bwd: Vec<Tex2d>,
    scratch: Vec<Tex2d>,
    unsure_map: Option<Tex2d>,
    block_map: Option<Tex2d>,
    gate_tex: Option<Tex2d>,
    tiles: Option<Tex2d>,
    dummy_flow: Tex2d,
    size: (u32, u32),
    work: (u32, u32),

    pending: bool,
    awaiting: Option<f64>,
    readback_buf: Option<(wgpu::Buffer, u32, u32)>,
    readback_state: Arc<AtomicU8>, // 0 idle, 1 mapping, 2 ready, 3 failed

    results: Vec<Moves>,
    shown: Option<Turn>,
    queued: Option<Turn>,
    work_arrived: f64,
    work_span: f64,
    pacer: Pacer,
    counts: [u32; 3],
    pub last_kind: FrameKind,
    pub last_cost_ms: f32,
    pub tune: [f32; 4],
    pub rate: u32,
    rates: RateMeter,
    pub given_fps: Option<f64>,
    pub gate_max: f32,
    pub debug: i32,
}

impl SmoothWgpu {
    pub fn new(device: wgpu::Device, queue: wgpu::Queue) -> Self {
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("smooth-linear"),
            address_mode_u: wgpu::AddressMode::ClampToEdge,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        let copy_pipe = build_pipe(
            &device,
            "smooth-copy",
            COPY_FS_WGSL,
            &[bgl_sampler(0), bgl_tex_filter(1)],
            wgpu::TextureFormat::Rgba8Unorm,
        );
        let luma_pipe = build_pipe(
            &device,
            "smooth-luma",
            LUMA_FS_WGSL,
            &[bgl_uniform(0), bgl_sampler(1), bgl_tex_filter(2)],
            wgpu::TextureFormat::R8Unorm,
        );
        let down_pipe = build_pipe(
            &device,
            "smooth-down",
            DOWN_FS_WGSL,
            &[bgl_uniform(0), bgl_sampler(1), bgl_tex_filter(2)],
            wgpu::TextureFormat::R8Unorm,
        );
        let diff_pipe = build_pipe(
            &device,
            "smooth-diff",
            DIFF_FS_WGSL,
            &[bgl_uniform(0), bgl_tex_nofilter(1), bgl_tex_nofilter(2)],
            wgpu::TextureFormat::Rgba8Unorm,
        );
        let flow_entries = [bgl_uniform(0), bgl_sampler(1), bgl_tex_filter(2), bgl_tex_filter(3), bgl_tex_filter(4)];
        let flow_wide_pipe = build_pipe(
            &device,
            "smooth-flow-wide",
            &FLOW_FS_WGSL.replace("__RADIUS__", "4"),
            &flow_entries,
            wgpu::TextureFormat::Rgba16Float,
        );
        let flow_pipe = build_pipe(
            &device,
            "smooth-flow",
            &FLOW_FS_WGSL.replace("__RADIUS__", "1"),
            &flow_entries,
            wgpu::TextureFormat::Rgba16Float,
        );
        let median_pipe = build_pipe(
            &device,
            "smooth-median",
            MEDIAN_FS_WGSL,
            &[bgl_tex_nofilter(0)],
            wgpu::TextureFormat::Rgba16Float,
        );
        let unsure_pipe = build_pipe(
            &device,
            "smooth-unsure",
            UNSURE_FS_WGSL,
            &[bgl_uniform(0), bgl_sampler(1), bgl_tex_filter(2), bgl_tex_filter(3)],
            wgpu::TextureFormat::R8Unorm,
        );
        let block_pipe = build_pipe(
            &device,
            "smooth-block",
            BLOCK_FS_WGSL,
            &[bgl_tex_nofilter(0)],
            wgpu::TextureFormat::R8Unorm,
        );
        let gate_pipe = build_pipe(
            &device,
            "smooth-gate",
            GATE_FS_WGSL,
            &[bgl_tex_nofilter(0)],
            wgpu::TextureFormat::Rgba8Unorm,
        );
        let warp_pipe = build_pipe(
            &device,
            "smooth-warp",
            WARP_FS_WGSL,
            &[bgl_uniform(0), bgl_sampler(1), bgl_tex_filter(2), bgl_tex_filter(3), bgl_tex_filter(4), bgl_tex_nofilter(5)],
            wgpu::TextureFormat::Rgba8Unorm,
        );

        let down_ubufs = std::array::from_fn(|i| ubuf(&device, &format!("sm-down-u{i}"), 16));
        let diff_ubuf = ubuf(&device, "sm-diff-u", 16);
        let flow_ubufs_fwd = std::array::from_fn(|i| ubuf(&device, &format!("sm-flowf-u{i}"), 16));
        let flow_ubufs_bwd = std::array::from_fn(|i| ubuf(&device, &format!("sm-flowb-u{i}"), 16));
        let unsure_ubuf = ubuf(&device, "sm-unsure-u", 16);
        let warp_ubuf = ubuf(&device, "sm-warp-u", 48);
        let dummy_flow = Tex2d::new(&device, "sm-dummy-flow", 1, 1, wgpu::TextureFormat::Rgba16Float, wgpu::TextureUsages::empty());

        Self {
            device,
            queue,
            sampler,
            copy_pipe,
            luma_pipe,
            down_pipe,
            diff_pipe,
            flow_wide_pipe,
            flow_pipe,
            median_pipe,
            unsure_pipe,
            block_pipe,
            gate_pipe,
            warp_pipe,
            down_ubufs,
            diff_ubuf,
            flow_ubufs_fwd,
            flow_ubufs_bwd,
            unsure_ubuf,
            warp_ubuf,
            slots: Vec::new(),
            prev: 0,
            cur: 0,
            incoming: 1,
            drawings: 0,
            fwd: Vec::new(),
            bwd: Vec::new(),
            scratch: Vec::new(),
            unsure_map: None,
            block_map: None,
            gate_tex: None,
            tiles: None,
            dummy_flow,
            size: (0, 0),
            work: (0, 0),
            pending: false,
            awaiting: None,
            readback_buf: None,
            readback_state: Arc::new(AtomicU8::new(0)),
            results: Vec::new(),
            shown: None,
            queued: None,
            work_arrived: 0.0,
            work_span: 0.0,
            pacer: Pacer::new(),
            counts: [0; 3],
            last_kind: FrameKind::Cut,
            last_cost_ms: 0.0,
            tune: TUNE,
            rate: 0,
            rates: RateMeter::default(),
            given_fps: None,
            gate_max: GATE_MAX,
            debug: 0,
        }
    }

    pub fn set_rate(&mut self, rate: u32) {
        self.rate = rate;
    }

    pub fn set_fps(&mut self, fps: f64) {
        self.given_fps = (fps > 0.0).then_some(fps);
    }

    fn ensure(&mut self, w: u32, h: u32) {
        if self.size == (w, h) && !self.slots.is_empty() {
            return;
        }
        self.slots.clear();
        self.fwd.clear();
        self.bwd.clear();
        self.scratch.clear();
        self.results.clear();
        self.shown = None;
        self.queued = None;
        self.awaiting = None;
        self.pending = false;
        self.readback_buf = None;
        self.readback_state.store(0, Ordering::Release);

        let (fw, fh) = (w, h);
        let (ww, wh) = work_size(fw, fh);
        self.work = (ww, wh);
        for s_idx in 0..SLOTS {
            let rgba = Tex2d::new(&self.device, &format!("sm-slot-{s_idx}"), fw, fh, wgpu::TextureFormat::Rgba8Unorm, wgpu::TextureUsages::empty());
            let mut levels = Vec::with_capacity(5);
            for d in [2u32, 4, 8, 16, 32] {
                levels.push(Tex2d::new(
                    &self.device,
                    &format!("sm-l-{s_idx}-{d}"),
                    ww.div_ceil(d),
                    wh.div_ceil(d),
                    wgpu::TextureFormat::R8Unorm,
                    wgpu::TextureUsages::empty(),
                ));
            }
            self.slots.push(Slot { rgba, levels });
        }
        for &(d, _) in &LEVELS {
            self.fwd.push(Tex2d::new(&self.device, "sm-fwd", ww.div_ceil(d), wh.div_ceil(d), wgpu::TextureFormat::Rgba16Float, wgpu::TextureUsages::empty()));
            self.bwd.push(Tex2d::new(&self.device, "sm-bwd", ww.div_ceil(d), wh.div_ceil(d), wgpu::TextureFormat::Rgba16Float, wgpu::TextureUsages::empty()));
            self.scratch.push(Tex2d::new(&self.device, "sm-scr", ww.div_ceil(d), wh.div_ceil(d), wgpu::TextureFormat::Rgba16Float, wgpu::TextureUsages::empty()));
        }
        let fine = LEVELS[LEVELS.len() - 1].0;
        let (uw, uh) = (ww.div_ceil(fine), wh.div_ceil(fine));
        self.unsure_map = Some(Tex2d::new(&self.device, "sm-unsure", uw, uh, wgpu::TextureFormat::R8Unorm, wgpu::TextureUsages::empty()));
        self.block_map = Some(Tex2d::new(&self.device, "sm-block", uw.div_ceil(8), uh.div_ceil(8), wgpu::TextureFormat::R8Unorm, wgpu::TextureUsages::empty()));
        self.gate_tex = Some(Tex2d::new(&self.device, "sm-gate", 1, 1, wgpu::TextureFormat::Rgba8Unorm, wgpu::TextureUsages::empty()));
        for _ in 0..3 {
            self.results.push(Moves {
                fwd: Tex2d::new(&self.device, "sm-res-f", uw, uh, wgpu::TextureFormat::Rgba16Float, wgpu::TextureUsages::empty()),
                bwd: Tex2d::new(&self.device, "sm-res-b", uw, uh, wgpu::TextureFormat::Rgba16Float, wgpu::TextureUsages::empty()),
                gate: Tex2d::new(&self.device, "sm-res-g", 1, 1, wgpu::TextureFormat::Rgba8Unorm, wgpu::TextureUsages::empty()),
            });
        }
        let l8 = &self.slots[0].levels[2];
        let (tw, th) = (l8.w.div_ceil(8).max(1), l8.h.div_ceil(8).max(1));
        let tiles = Tex2d::new(&self.device, "sm-tiles", tw, th, wgpu::TextureFormat::Rgba8Unorm, wgpu::TextureUsages::COPY_SRC);
        let align = wgpu::COPY_BYTES_PER_ROW_ALIGNMENT;
        let padded = (tw * 4).div_ceil(align) * align;
        let rb = self.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("sm-tiles-rb"),
            size: u64::from(padded) * u64::from(th),
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        self.readback_buf = Some((rb, padded, th));
        self.tiles = Some(tiles);
        self.size = (w, h);
        self.forget();
    }

    pub fn push(&mut self, src_view: &wgpu::TextureView, w: u32, h: u32, now_ms: f64) -> Result<(), String> {
        if w == 0 || h == 0 {
            return Err("no picture yet".into());
        }
        let started = std::time::Instant::now();
        self.ensure(w, h);
        self.settle(now_ms);

        let inc = self.incoming;
        let mut enc = self.device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("sm-push") });

        // Copy source frame into incoming slot.
        let copy_bg = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("sm-copy-bg"),
            layout: &self.copy_pipe.1,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::Sampler(&self.sampler) },
                wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::TextureView(src_view) },
            ],
        });
        run_quad(&mut enc, "sm-copy", &self.slots[inc].rgba.view, &self.copy_pipe.0, &copy_bg);

        // Brightness pyramid.
        for i in 0..5 {
            let (lw, lh) = (self.slots[inc].levels[i].w, self.slots[inc].levels[i].h);
            self.queue.write_buffer(&self.down_ubufs[i], 0, &pack_f32x4([0.5 / lw as f32, 0.5 / lh as f32, 0.0, 0.0]));
            let (pipe, bgl) = if i == 0 { &self.luma_pipe } else { &self.down_pipe };
            let from_view = if i == 0 { &self.slots[inc].rgba.view } else { &self.slots[inc].levels[i - 1].view };
            let bg = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("sm-pyr-bg"),
                layout: bgl,
                entries: &[
                    wgpu::BindGroupEntry { binding: 0, resource: self.down_ubufs[i].as_entire_binding() },
                    wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::Sampler(&self.sampler) },
                    wgpu::BindGroupEntry { binding: 2, resource: wgpu::BindingResource::TextureView(from_view) },
                ],
            });
            run_quad(&mut enc, "sm-pyr", &self.slots[inc].levels[i].view, pipe, &bg);
        }

        if self.drawings == 0 {
            self.queue.submit([enc.finish()]);
            self.take(FrameKind::Cut, now_ms);
        } else {
            let la = &self.slots[inc].levels[2];
            let lb = &self.slots[self.cur].levels[2];
            let mut du = [0u8; 16];
            du[0..4].copy_from_slice(&(la.w as i32).to_le_bytes());
            du[4..8].copy_from_slice(&(la.h as i32).to_le_bytes());
            self.queue.write_buffer(&self.diff_ubuf, 0, &du);
            let diff_bg = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("sm-diff-bg"),
                layout: &self.diff_pipe.1,
                entries: &[
                    wgpu::BindGroupEntry { binding: 0, resource: self.diff_ubuf.as_entire_binding() },
                    wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::TextureView(&la.view) },
                    wgpu::BindGroupEntry { binding: 2, resource: wgpu::BindingResource::TextureView(&lb.view) },
                ],
            });
            let tiles = self.tiles.as_ref().unwrap();
            run_quad(&mut enc, "sm-diff", &tiles.view, &self.diff_pipe.0, &diff_bg);
            let (rb, padded, th) = self.readback_buf.as_ref().unwrap();
            enc.copy_texture_to_buffer(
                tiles.tex.as_image_copy(),
                wgpu::TexelCopyBufferInfo {
                    buffer: rb,
                    layout: wgpu::TexelCopyBufferLayout {
                        offset: 0,
                        bytes_per_row: Some(*padded),
                        rows_per_image: Some(*th),
                    },
                },
                wgpu::Extent3d { width: tiles.w, height: tiles.h, depth_or_array_layers: 1 },
            );
            self.queue.submit([enc.finish()]);
            let st = self.readback_state.clone();
            st.store(1, Ordering::Release);
            let slice = rb.slice(..);
            slice.map_async(wgpu::MapMode::Read, move |r| {
                st.store(if r.is_ok() { 2 } else { 3 }, Ordering::Release);
            });
            self.awaiting = Some(now_ms);
        }
        self.last_cost_ms = started.elapsed().as_secs_f32() * 1000.0;
        Ok(())
    }

    pub fn advance(&mut self, now_ms: f64) {
        self.roll(now_ms);
        if self.awaiting.is_some() {
            self.read_change(false);
        } else if self.pending {
            self.search_back(now_ms);
        }
    }

    pub fn settle(&mut self, now_ms: f64) {
        if self.awaiting.is_some() {
            self.read_change(true);
        }
        if self.pending {
            self.search_back(now_ms);
        }
    }

    fn read_change(&mut self, wait: bool) {
        let Some(arrived) = self.awaiting else { return };
        if self.readback_state.load(Ordering::Acquire) == 1 {
            let _ = self.device.poll(if wait {
                wgpu::PollType::wait_indefinitely()
            } else {
                wgpu::PollType::Poll
            });
        }
        let state = self.readback_state.load(Ordering::Acquire);
        if state == 1 {
            return;
        }
        let kind = if state == 2 {
            let Some(tiles) = self.tiles.as_ref() else { return };
            let Some((rb, padded, th)) = self.readback_buf.as_ref() else { return };
            let slice = rb.slice(..);
            let k = if let Ok(mapped) = slice.get_mapped_range() {
                let mut vals = Vec::with_capacity((tiles.w * *th) as usize);
                for row in 0..*th as usize {
                    let row_slice = &mapped[row * *padded as usize..row * *padded as usize + (tiles.w * 4) as usize];
                    for c in row_slice.chunks_exact(4) {
                        vals.push(f32::from(c[0]));
                    }
                }
                drop(mapped);
                classify(&vals)
            } else {
                FrameKind::Cut
            };
            rb.unmap();
            k
        } else {
            FrameKind::Cut
        };
        self.readback_state.store(0, Ordering::Release);
        self.awaiting = None;
        self.take(kind, arrived);
    }

    fn take(&mut self, kind: FrameKind, arrived: f64) {
        self.counts[match kind {
            FrameKind::New => 0,
            FrameKind::Repeat => 1,
            FrameKind::Cut => 2,
        }] += 1;
        self.pacer.on_frame(arrived, kind);
        self.rates.add(arrived);
        self.last_kind = kind;
        if kind == FrameKind::Repeat {
            return;
        }
        let inc = self.incoming;
        self.prev = self.cur;
        self.cur = inc;
        self.pending = false;
        let paired = kind == FrameKind::New && self.drawings > 0;
        self.drawings = (self.drawings + 1).min(2);
        self.incoming = self.free_slot();
        if paired {
            self.work_arrived = arrived;
            self.work_span = self.pacer.span();
            let mut enc = self.device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("sm-search-fwd") });
            self.search(&mut enc, self.prev, self.cur, true);
            self.queue.submit([enc.finish()]);
            self.pending = true;
        } else {
            let start = arrived + self.pacer.frame_ms();
            self.enqueue(Turn { p: inc, n: inc, moves: None, start, span: 0.0 });
        }
    }

    fn search_back(&mut self, _now_ms: f64) {
        let mut enc = self.device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("sm-search-bwd") });
        self.search(&mut enc, self.cur, self.prev, false);
        self.judge(&mut enc);
        self.queue.submit([enc.finish()]);
        self.pending = false;
        let used = [self.shown.and_then(|t| t.moves), self.queued.and_then(|t| t.moves)];
        let Some(spare) = (0..self.results.len()).find(|i| !used.contains(&Some(*i))) else { return };
        let r = &mut self.results[spare];
        if let (Some(f), Some(b), Some(g)) = (self.fwd.last_mut(), self.bwd.last_mut(), self.gate_tex.as_mut()) {
            std::mem::swap(f, &mut r.fwd);
            std::mem::swap(b, &mut r.bwd);
            std::mem::swap(g, &mut r.gate);
        }
        let start = self.work_arrived + self.pacer.frame_ms();
        self.enqueue(Turn { p: self.prev, n: self.cur, moves: Some(spare), start, span: self.work_span });
    }

    fn search(&self, enc: &mut wgpu::CommandEncoder, a: usize, b: usize, forward: bool) {
        let out = if forward { &self.fwd } else { &self.bwd };
        let ubufs = if forward { &self.flow_ubufs_fwd } else { &self.flow_ubufs_bwd };
        for (i, &(d, wide)) in LEVELS.iter().enumerate() {
            let (pipe, bgl) = if wide { &self.flow_wide_pipe } else { &self.flow_pipe };
            let li = d.trailing_zeros() as usize - 1;
            let la = &self.slots[a].levels[li];
            let lb = &self.slots[b].levels[li];
            let mut ub = [0u8; 16];
            ub[0..4].copy_from_slice(&(la.w as f32).to_le_bytes());
            ub[4..8].copy_from_slice(&(la.h as f32).to_le_bytes());
            ub[8..12].copy_from_slice(&(d as f32).to_le_bytes());
            ub[12..16].copy_from_slice(&i32::from(i > 0).to_le_bytes());
            self.queue.write_buffer(&ubufs[i], 0, &ub);
            let init_view = if i > 0 { &out[i - 1].view } else { &self.dummy_flow.view };
            let fbg = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("sm-flow-bg"),
                layout: bgl,
                entries: &[
                    wgpu::BindGroupEntry { binding: 0, resource: ubufs[i].as_entire_binding() },
                    wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::Sampler(&self.sampler) },
                    wgpu::BindGroupEntry { binding: 2, resource: wgpu::BindingResource::TextureView(&la.view) },
                    wgpu::BindGroupEntry { binding: 3, resource: wgpu::BindingResource::TextureView(&lb.view) },
                    wgpu::BindGroupEntry { binding: 4, resource: wgpu::BindingResource::TextureView(init_view) },
                ],
            });
            run_quad(enc, "sm-flow", &self.scratch[i].view, pipe, &fbg);
            let mbg = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("sm-med-bg"),
                layout: &self.median_pipe.1,
                entries: &[wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::TextureView(&self.scratch[i].view) }],
            });
            run_quad(enc, "sm-med", &out[i].view, &self.median_pipe.0, &mbg);
        }
    }

    fn judge(&self, enc: &mut wgpu::CommandEncoder) {
        let (Some(map), Some(blocks), Some(gate)) = (&self.unsure_map, &self.block_map, &self.gate_tex) else {
            return;
        };
        let (f, b) = (self.fwd.last().unwrap(), self.bwd.last().unwrap());
        self.queue.write_buffer(&self.unsure_ubuf, 0, &pack_f32x4([self.work.0 as f32, self.work.1 as f32, 0.0, 0.0]));
        let ubg = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("sm-unsure-bg"),
            layout: &self.unsure_pipe.1,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: self.unsure_ubuf.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::Sampler(&self.sampler) },
                wgpu::BindGroupEntry { binding: 2, resource: wgpu::BindingResource::TextureView(&f.view) },
                wgpu::BindGroupEntry { binding: 3, resource: wgpu::BindingResource::TextureView(&b.view) },
            ],
        });
        run_quad(enc, "sm-unsure", &map.view, &self.unsure_pipe.0, &ubg);

        let bbg = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("sm-block-bg"),
            layout: &self.block_pipe.1,
            entries: &[wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::TextureView(&map.view) }],
        });
        run_quad(enc, "sm-block", &blocks.view, &self.block_pipe.0, &bbg);

        let gbg = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("sm-gate-bg"),
            layout: &self.gate_pipe.1,
            entries: &[wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::TextureView(&blocks.view) }],
        });
        run_quad(enc, "sm-gate", &gate.view, &self.gate_pipe.0, &gbg);
    }

    fn enqueue(&mut self, t: Turn) {
        if self.shown.is_none() {
            self.shown = Some(t);
        } else {
            if let Some(q) = self.queued.take() {
                self.shown = Some(q);
            }
            self.queued = Some(t);
        }
    }

    fn free_slot(&self) -> usize {
        let mut used = vec![self.prev, self.cur];
        for t in [self.shown, self.queued].into_iter().flatten() {
            used.push(t.p);
            used.push(t.n);
        }
        (0..SLOTS).find(|i| !used.contains(i)).unwrap_or((self.cur + 1) % SLOTS)
    }

    fn turn_at(&self, now_ms: f64) -> Option<Turn> {
        match self.queued {
            Some(q) if now_ms >= q.start => Some(q),
            _ => self.shown,
        }
    }

    fn roll(&mut self, now_ms: f64) {
        if let Some(q) = self.queued
            && now_ms >= q.start
        {
            self.shown = Some(q);
            self.queued = None;
        }
    }

    pub fn has_output(&self) -> bool {
        self.shown.is_some()
    }

    pub fn moving(&self, now_ms: f64) -> bool {
        self.awaiting.is_some() || self.pending || self.queued.is_some() || self.phase(now_ms) < 1.0
    }

    pub fn phase(&self, now_ms: f64) -> f32 {
        match self.turn_at(now_ms) {
            Some(t) if t.moves.is_some() && t.span > 0.0 => {
                let frame = self.given_fps.or(self.rates.fps()).map_or(self.pacer.frame_ms(), |f| 1000.0 / f);
                stepped(now_ms - t.start, t.span, frame, self.rate)
            }
            _ => 1.0,
        }
    }

    pub fn draw(&self, enc: &mut wgpu::CommandEncoder, dst_view: &wgpu::TextureView, now_ms: f64) {
        let Some(turn) = self.turn_at(now_ms) else { return };
        let t = self.phase(now_ms);
        let p = &self.slots[turn.p].rgba;
        let n = &self.slots[turn.n].rgba;
        let moves = turn.moves.map(|i| &self.results[i]);
        let fwd_view = moves.map_or(&self.dummy_flow.view, |m| &m.fwd.view);
        let gate_view = moves.map_or(&n.view, |m| &m.gate.view);

        let mut wu = [0u8; 48];
        let mut off = 0usize;
        for f in [
            self.work.0 as f32,
            self.work.1 as f32,
            t,
            if moves.is_some() { self.gate_max } else { 2.0 },
            self.tune[0],
            self.tune[1],
            self.tune[2],
            self.tune[3],
        ] {
            wu[off..off + 4].copy_from_slice(&f.to_le_bytes());
            off += 4;
        }
        wu[32..36].copy_from_slice(&self.debug.to_le_bytes());
        self.queue.write_buffer(&self.warp_ubuf, 0, &wu);

        let bg = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("sm-warp-bg"),
            layout: &self.warp_pipe.1,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: self.warp_ubuf.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::Sampler(&self.sampler) },
                wgpu::BindGroupEntry { binding: 2, resource: wgpu::BindingResource::TextureView(&p.view) },
                wgpu::BindGroupEntry { binding: 3, resource: wgpu::BindingResource::TextureView(&n.view) },
                wgpu::BindGroupEntry { binding: 4, resource: wgpu::BindingResource::TextureView(fwd_view) },
                wgpu::BindGroupEntry { binding: 5, resource: wgpu::BindingResource::TextureView(gate_view) },
            ],
        });
        run_quad(enc, "sm-warp", dst_view, &self.warp_pipe.0, &bg);
    }

    pub fn reset(&mut self) {
        self.forget();
    }

    fn forget(&mut self) {
        // Ensure any in-flight map_async on `readback_buf` is settled and unmapped before reuse.
        if self.readback_state.load(Ordering::Acquire) == 1 {
            let _ = self.device.poll(wgpu::PollType::wait_indefinitely());
        }
        if self.readback_state.load(Ordering::Acquire) == 2
            && let Some((rb, _, _)) = self.readback_buf.as_ref()
        {
            rb.unmap();
        }
        self.drawings = 0;
        self.prev = 0;
        self.cur = 0;
        self.incoming = 1;
        self.pending = false;
        self.awaiting = None;
        self.shown = None;
        self.queued = None;
        self.rates.restart();
        self.pacer.reset();
        self.readback_state.store(0, Ordering::Release);
    }
}
