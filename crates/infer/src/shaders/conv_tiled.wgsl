// The fast convolution for filters up to 3x3 without groups, stride or spacing. A workgroup of 16x16
// invocations makes a block of 16 x 32 pixels for 16 output channels. Four input channels
// at a time, the block's pixels (with their border) and the weights are copied into
// workgroup memory once and read from there by everyone; each invocation then makes two
// pixels (one above the other) for all 16 channels.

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
@group(0) @binding(2) var<storage, read> wt: array<vec4<f32>>;   // [cout4][cin][kh][kw]
@group(0) @binding(3) var<storage, read> bias: array<vec4<f32>>;
@group(0) @binding(4) var<storage, read> slope: array<vec4<f32>>;
@group(0) @binding(5) var<storage, read_write> y: array<f32>;

// The filter size, fixed when the program is made so its loops unroll.
override KH: u32 = 3u;
override KW: u32 = 3u;

const TW: u32 = 16u;
const TH: u32 = 32u;
const OB: u32 = 4u;    // output channels in fours: 16 channels
const CI: u32 = 4u;    // input channels per round
const ROWS: u32 = 34u; // TH + 2
const COLS: u32 = 18u; // TW + 2

var<workgroup> sx: array<f32, 2448>;      // CI * ROWS * COLS
var<workgroup> sw: array<vec4<f32>, 144>; // OB * CI * 9

fn activate(v: vec4<f32>, ob: u32) -> vec4<f32> {
    switch p.act {
        case 1u: { return max(v, vec4<f32>(0.0)); }
        case 2u: { return max(v, vec4<f32>(0.0)) + slope[ob] * min(v, vec4<f32>(0.0)); }
        case 3u: { return clamp(v, vec4<f32>(p.lo), vec4<f32>(p.hi)); }
        case 4u: { return 1.0 / (1.0 + exp(-v)); }
        case 5u: { return clamp(p.lo * v + p.hi, vec4<f32>(0.0), vec4<f32>(1.0)); }
        default: { return v; }
    }
}

@compute @workgroup_size(16, 16, 1)
fn main(@builtin(local_invocation_id) l: vec3<u32>, @builtin(workgroup_id) wg: vec3<u32>) {
    let ox0 = wg.x * TW;
    let oy0 = wg.y * TH;
    // The z dimension covers the pictures in the batch, then the channel blocks.
    let nb = wg.z / p.zg;
    let ob0 = (wg.z % p.zg) * OB;
    let xb = nb * p.cin * p.h * p.w;
    let lid = l.y * 16u + l.x;
    let kk = KH * KW;
    let rows = TH + KH - 1u;
    let cols = TW + KW - 1u;

    let bias0 = select(vec4<f32>(0.0), bias[ob0], ob0 < p.cout4);
    let bias1 = select(vec4<f32>(0.0), bias[ob0 + 1u], ob0 + 1u < p.cout4);
    let bias2 = select(vec4<f32>(0.0), bias[ob0 + 2u], ob0 + 2u < p.cout4);
    let bias3 = select(vec4<f32>(0.0), bias[ob0 + 3u], ob0 + 3u < p.cout4);
    // Two pixels (a: the upper, b: the lower) for four groups of four channels.
    var a0 = bias0; var a1 = bias1; var a2 = bias2; var a3 = bias3;
    var b0 = bias0; var b1 = bias1; var b2 = bias2; var b3 = bias3;

    for (var ci0 = 0u; ci0 < p.cin; ci0 += CI) {
        // The block's pixels and border, for CI input channels.
        // Every invocation goes round the same number of times (Windows' shader compiler
        // insists on that before a barrier); the last round's extras do nothing.
        let n_in = CI * rows * cols;
        for (var round = 0u; round < (n_in + 255u) / 256u; round++) {
            let i = lid + round * 256u;
            if (i >= n_in) { continue; }
            let c = i / (rows * cols);
            let r = (i / cols) % rows;
            let q = i % cols;
            let iy = i32(oy0 + r) - i32(p.pad_t);
            let ix = i32(ox0 + q) - i32(p.pad_l);
            var v = 0.0;
            if (ci0 + c < p.cin && iy >= 0 && iy < i32(p.h) && ix >= 0 && ix < i32(p.w)) {
                v = x[xb + ((ci0 + c) * p.h + u32(iy)) * p.w + u32(ix)];
            }
            sx[(c * ROWS + r) * COLS + q] = v;
        }
        // The weights for those channels.
        let n_w = OB * CI * kk;
        for (var round = 0u; round < (n_w + 255u) / 256u; round++) {
            let i = lid + round * 256u;
            if (i >= n_w) { continue; }
            let o = i / (CI * kk);
            let c = (i / kk) % CI;
            let k = i % kk;
            var v = vec4<f32>(0.0);
            if (ob0 + o < p.cout4 && ci0 + c < p.cin) {
                v = wt[((ob0 + o) * p.cin + ci0 + c) * kk + k];
            }
            sw[(o * CI + c) * 9u + k] = v;
        }
        workgroupBarrier();

        for (var c = 0u; c < CI; c++) {
            for (var ky = 0u; ky < KH; ky++) {
                for (var kx = 0u; kx < KW; kx++) {
                    let base = (c * ROWS + l.y * 2u + ky) * COLS + l.x + kx;
                    let v0 = sx[base];
                    let v1 = sx[base + COLS];
                    let wi = c * 9u + ky * KW + kx;
                    let w0 = sw[wi];
                    let w1 = sw[36u + wi];
                    let w2 = sw[72u + wi];
                    let w3 = sw[108u + wi];
                    a0 += v0 * w0; a1 += v0 * w1; a2 += v0 * w2; a3 += v0 * w3;
                    b0 += v1 * w0; b1 += v1 * w1; b2 += v1 * w2; b3 += v1 * w3;
                }
            }
        }
        workgroupBarrier();
    }

    let plane = p.oh * p.ow;
    let yb = nb * p.cout * plane;
    let ox = ox0 + l.x;
    let oy = oy0 + l.y * 2u;
    if (ox < p.ow) {
        if (oy < p.oh) { put(yb + oy * p.ow + ox, plane, ob0, a0, a1, a2, a3); }
        if (oy + 1u < p.oh) { put(yb + (oy + 1u) * p.ow + ox, plane, ob0, b0, b1, b2, b3); }
    }
}

fn put(pix: u32, plane: u32, ob0: u32, v0: vec4<f32>, v1: vec4<f32>, v2: vec4<f32>, v3: vec4<f32>) {
    put4(pix, plane, ob0, v0);
    put4(pix, plane, ob0 + 1u, v1);
    put4(pix, plane, ob0 + 2u, v2);
    put4(pix, plane, ob0 + 3u, v3);
}

fn put4(pix: u32, plane: u32, ob: u32, raw: vec4<f32>) {
    if (ob >= p.cout4) { return; }
    let v = activate(raw, ob);
    for (var k = 0u; k < 4u; k++) {
        if (ob * 4u + k < p.cout) { y[(ob * 4u + k) * plane + pix] = v[k]; }
    }
}
