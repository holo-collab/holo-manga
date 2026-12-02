// Three channels of numbers from 0 to 1 back to 8-bit RGBA pixels, fully opaque.
struct P { n: u32, pad0: u32, pad1: u32, pad2: u32 }
@group(0) @binding(0) var<uniform> p: P;
@group(0) @binding(1) var<storage, read> src: array<f32>;
@group(0) @binding(3) var<storage, read_write> dst: array<u32>;

fn byte(v: f32) -> u32 {
    // Halves round away from zero, as the processor's conversion does.
    return u32(floor(clamp(v * 255.0, 0.0, 255.0) + 0.5));
}

@compute @workgroup_size(256)
fn main(@builtin(global_invocation_id) g: vec3<u32>, @builtin(num_workgroups) nw: vec3<u32>) {
    let i = g.x + g.y * nw.x * 256u;
    if (i >= p.n) { return; }
    dst[i] = byte(src[i]) | (byte(src[p.n + i]) << 8u) | (byte(src[2u * p.n + i]) << 16u) | (255u << 24u);
}
