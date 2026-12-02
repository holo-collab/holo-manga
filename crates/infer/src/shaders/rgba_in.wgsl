// 8-bit RGBA pixels (one u32 each) to three channels of numbers from 0 to 1.
struct P { n: u32, pad0: u32, pad1: u32, pad2: u32 }
@group(0) @binding(0) var<uniform> p: P;
@group(0) @binding(1) var<storage, read> src: array<u32>;
@group(0) @binding(3) var<storage, read_write> dst: array<f32>;

@compute @workgroup_size(256)
fn main(@builtin(global_invocation_id) g: vec3<u32>, @builtin(num_workgroups) nw: vec3<u32>) {
    let i = g.x + g.y * nw.x * 256u;
    if (i >= p.n) { return; }
    let v = src[i];
    dst[i] = f32(v & 255u) / 255.0;
    dst[p.n + i] = f32((v >> 8u) & 255u) / 255.0;
    dst[2u * p.n + i] = f32((v >> 16u) & 255u) / 255.0;
}
