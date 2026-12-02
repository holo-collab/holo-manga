// Convolution for any filter, stride, spacing and grouping, with its activation applied
// on the way out. `main` makes four output channels of one pixel per invocation, with the
// weights stored four output channels to a vec4; `single` makes one channel (for groups
// whose size isn't a multiple of four), with the weights in the file's own order.

struct P {
    cin: u32, cout: u32, h: u32, w: u32,
    oh: u32, ow: u32, kh: u32, kw: u32,
    pad_t: u32, pad_l: u32, cin_g: u32, cout_g: u32,
    act: u32, lo: f32, hi: f32, cout4: u32,
    sh: u32, sw: u32, dh: u32, dw: u32,
    zg: u32, pad0: u32, pad1: u32, pad2: u32,
}

@group(0) @binding(0) var<uniform> p: P;
@group(0) @binding(1) var<storage, read> x: array<f32>;
@group(0) @binding(2) var<storage, read> wt: array<vec4<f32>>;
@group(0) @binding(3) var<storage, read> bias: array<vec4<f32>>;
@group(0) @binding(4) var<storage, read> slope: array<vec4<f32>>;
@group(0) @binding(5) var<storage, read_write> y: array<f32>;

fn activate(v: vec4<f32>, s: vec4<f32>) -> vec4<f32> {
    switch p.act {
        case 1u: { return max(v, vec4<f32>(0.0)); }
        case 2u: { return max(v, vec4<f32>(0.0)) + s * min(v, vec4<f32>(0.0)); }
        case 3u: { return clamp(v, vec4<f32>(p.lo), vec4<f32>(p.hi)); }
        case 4u: { return 1.0 / (1.0 + exp(-v)); }
        case 5u: { return clamp(p.lo * v + p.hi, vec4<f32>(0.0), vec4<f32>(1.0)); }
        default: { return v; }
    }
}

@compute @workgroup_size(8, 8, 1)
fn main(@builtin(global_invocation_id) g: vec3<u32>) {
    let ox = g.x;
    let oy = g.y;
    let nb = g.z / p.zg;
    let ob = g.z % p.zg;
    if (ox >= p.ow || oy >= p.oh || ob >= p.cout4) { return; }
    let oc0 = ob * 4u;
    let ci0 = (oc0 / p.cout_g) * p.cin_g;
    let xb = nb * p.cin * p.h * p.w;
    var acc = bias[ob];
    for (var ci = 0u; ci < p.cin_g; ci++) {
        let plane = xb + (ci0 + ci) * p.h * p.w;
        let wrow = (ob * p.cin_g + ci) * p.kh;
        for (var ky = 0u; ky < p.kh; ky++) {
            let iy = i32(oy * p.sh + ky * p.dh) - i32(p.pad_t);
            if (iy < 0 || iy >= i32(p.h)) { continue; }
            let line = plane + u32(iy) * p.w;
            let wk = (wrow + ky) * p.kw;
            for (var kx = 0u; kx < p.kw; kx++) {
                let ix = i32(ox * p.sw + kx * p.dw) - i32(p.pad_l);
                if (ix < 0 || ix >= i32(p.w)) { continue; }
                acc += x[line + u32(ix)] * wt[wk + kx];
            }
        }
    }
    acc = activate(acc, slope[ob]);
    let plane_o = p.oh * p.ow;
    let at = nb * p.cout * plane_o + oy * p.ow + ox;
    for (var k = 0u; k < 4u; k++) {
        if (oc0 + k < p.cout) { y[at + (oc0 + k) * plane_o] = acc[k]; }
    }
}

fn w1(i: u32) -> f32 { return wt[i >> 2u][i & 3u]; }

@compute @workgroup_size(8, 8, 1)
fn single(@builtin(global_invocation_id) g: vec3<u32>) {
    let ox = g.x;
    let oy = g.y;
    let nb = g.z / p.zg;
    let oc = g.z % p.zg;
    if (ox >= p.ow || oy >= p.oh || oc >= p.cout) { return; }
    let ci0 = (oc / p.cout_g) * p.cin_g;
    let xb = nb * p.cin * p.h * p.w;
    var acc = bias[oc >> 2u][oc & 3u];
    for (var ci = 0u; ci < p.cin_g; ci++) {
        let plane = xb + (ci0 + ci) * p.h * p.w;
        let wrow = (oc * p.cin_g + ci) * p.kh;
        for (var ky = 0u; ky < p.kh; ky++) {
            let iy = i32(oy * p.sh + ky * p.dh) - i32(p.pad_t);
            if (iy < 0 || iy >= i32(p.h)) { continue; }
            let line = plane + u32(iy) * p.w;
            let wk = (wrow + ky) * p.kw;
            for (var kx = 0u; kx < p.kw; kx++) {
                let ix = i32(ox * p.sw + kx * p.dw) - i32(p.pad_l);
                if (ix < 0 || ix >= i32(p.w)) { continue; }
                acc += x[line + u32(ix)] * w1(wk + kx);
            }
        }
    }
    let v = activate(vec4<f32>(acc), vec4<f32>(slope[oc >> 2u][oc & 3u]));
    y[(nb * p.cout + oc) * p.oh * p.ow + oy * p.ow + ox] = v.x;
}
