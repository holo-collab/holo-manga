// The small steps: moving pixels about, adding, and activations on their own. One
// invocation per output number; big tensors spread over a second dispatch dimension.

struct P {
    n: u32, c: u32, h: u32, w: u32,   // the output: n numbers, c x h x w
    b: u32, off: u32, act: u32, mode: u32,
    lo: f32, hi: f32, pad0: u32, pad1: u32,
}

@group(0) @binding(0) var<uniform> p: P;
@group(0) @binding(1) var<storage, read> a: array<f32>;
@group(0) @binding(2) var<storage, read> b2: array<f32>;
@group(0) @binding(3) var<storage, read_write> y: array<f32>;
@group(0) @binding(4) var<storage, read> slope: array<f32>;

fn index(g: vec3<u32>, n: vec3<u32>) -> u32 {
    return g.x + g.y * n.x * 256u;
}

// DepthToSpace: CRD (mode 0) takes channel c*b*b + i*b + j, DCR (mode 1) i*b*C + j*C + c.
@compute @workgroup_size(256)
fn depth_to_space(@builtin(global_invocation_id) g: vec3<u32>, @builtin(num_workgroups) nw: vec3<u32>) {
    let i = index(g, nw);
    if (i >= p.n) { return; }
    let x = i % p.w;
    let yy = (i / p.w) % p.h;
    let c = i / (p.w * p.h);
    let bs = p.b;
    let ih = p.h / bs;
    let iw = p.w / bs;
    let sub = (yy % bs) * bs + (x % bs);
    var ic = c * bs * bs + sub;
    if (p.mode == 1u) { ic = sub * p.c + c; }
    y[i] = a[(ic * ih + yy / bs) * iw + x / bs];
}

// Nearest-neighbour enlarging by a whole number, corners lined up (asymmetric, floor).
@compute @workgroup_size(256)
fn resize_nearest(@builtin(global_invocation_id) g: vec3<u32>, @builtin(num_workgroups) nw: vec3<u32>) {
    let i = index(g, nw);
    if (i >= p.n) { return; }
    let x = i % p.w;
    let yy = (i / p.w) % p.h;
    let c = i / (p.w * p.h);
    let s = p.b;
    y[i] = a[(c * (p.h / s) + yy / s) * (p.w / s) + x / s];
}

@compute @workgroup_size(256)
fn add(@builtin(global_invocation_id) g: vec3<u32>, @builtin(num_workgroups) nw: vec3<u32>) {
    let i = index(g, nw);
    if (i >= p.n) { return; }
    y[i] = a[i] + b2[i];
}

// Copies a into y starting at off (joining tensors along channels).
@compute @workgroup_size(256)
fn copy(@builtin(global_invocation_id) g: vec3<u32>, @builtin(num_workgroups) nw: vec3<u32>) {
    let i = index(g, nw);
    if (i >= p.n) { return; }
    y[p.off + i] = a[i];
}

@compute @workgroup_size(256)
fn act(@builtin(global_invocation_id) g: vec3<u32>, @builtin(num_workgroups) nw: vec3<u32>) {
    let i = index(g, nw);
    if (i >= p.n) { return; }
    let v = a[i];
    switch p.act {
        case 1u: { y[i] = max(v, 0.0); }
        case 2u: { y[i] = max(v, 0.0) + slope[i / (p.h * p.w)] * min(v, 0.0); }
        case 3u: { y[i] = clamp(v, p.lo, p.hi); }
        default: { y[i] = v; }
    }
}
