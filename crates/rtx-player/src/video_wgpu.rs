//! Native `wgpu` / Vulkan video renderer: planar YUV8 (`YUV420P`), semi-planar 8-bit (`NV12`),
//! planar YUV10 (`YUV420P10LE`), semi-planar 10-bit (`P010LE`), AV1 CDEF + GPU film grain,
//! opaque RGBA blit (D3D11->Vulkan imported textures / Anime4K / Smooth), ASS premultiplied subtitle
//! overlay, triple-buffered output texture ring, and optional staging readback for RTX CUDA or tests.

#[cfg(not(target_arch = "arm"))]
use holo_av1::Av1Frame;
#[cfg(target_arch = "arm")]
use crate::holo_backend::Av1Frame;

const QUAD_VS_WGSL: &str = r#"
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

const YUV_UNIFORMS_WGSL: &str = r#"
struct Params {
    uv_scale_y: vec2<f32>,
    uv_scale_uv: vec2<f32>,
    y_size: vec2<i32>,
    uv_size: vec2<i32>,
    apply_cdef: u32,
    grain_seed: u32,
    grain_amp: f32,
    bt2020: u32,
    full_range: u32,
    semiplanar: u32,
    max_val: f32,
    bd_shift: u32,
    sample_shift: u32,
    color_space: u32,
    color_trc: u32,
    rotation_quad: u32,
};

fn rotate_uv(uv: vec2<f32>, rot: u32) -> vec2<f32> {
    switch rot {
        case 1u: { return vec2<f32>(uv.y, 1.0 - uv.x); }
        case 2u: { return vec2<f32>(1.0 - uv.x, 1.0 - uv.y); }
        case 3u: { return vec2<f32>(1.0 - uv.y, uv.x); }
        default: { return uv; }
    }
}

fn off_k0(d: i32) -> vec2<i32> {
    switch d {
        case 0: { return vec2<i32>(1, -1); }
        case 1, 2, 3: { return vec2<i32>(1, 0); }
        case 4: { return vec2<i32>(1, 1); }
        default: { return vec2<i32>(0, 1); }
    }
}

fn off_k1(d: i32) -> vec2<i32> {
    switch d {
        case 0: { return vec2<i32>(2, -2); }
        case 1: { return vec2<i32>(2, -1); }
        case 2: { return vec2<i32>(2, 0); }
        case 3: { return vec2<i32>(2, 1); }
        case 4: { return vec2<i32>(2, 2); }
        case 5: { return vec2<i32>(1, 2); }
        case 6: { return vec2<i32>(0, 2); }
        default: { return vec2<i32>(-1, 2); }
    }
}

fn ulog2_u8(v0: i32) -> i32 {
    var v = v0;
    var r = 0;
    if (v >= 16) { r += 4; v = v >> 4u; }
    if (v >= 4) { r += 2; v = v >> 2u; }
    if (v >= 2) { r += 1; }
    return r;
}

fn constrain16(diff: i32, threshold: i32, shift: u32) -> i32 {
    let ad = abs(diff);
    let v = max(0, threshold - (ad >> shift));
    let m = min(ad, v);
    return select(m, -m, diff < 0);
}

fn gpu_grain(p: vec2<i32>, y: f32, seed: u32, amp: f32) -> f32 {
    var h = u32(p.x) * 374761393u + u32(p.y) * 668265263u + seed * 1442695041u;
    h = (h ^ (h >> 13u)) * 1274126177u;
    let n = f32(i32((h >> 24u) & 255u) - 128) / 128.0;
    let env = 1.0 - 0.5 * abs(y * 2.0 - 1.0);
    return n * amp * env;
}

fn pq_to_linear(v: vec3<f32>) -> vec3<f32> {
    let m1 = 0.1593017578125;
    let m2 = 78.84375;
    let c1 = 0.8359375;
    let c2 = 18.8515625;
    let c3 = 18.6875;
    let vp = pow(max(v, vec3<f32>(0.0)), vec3<f32>(1.0 / m2));
    let num = max(vp - vec3<f32>(c1), vec3<f32>(0.0));
    let den = max(vec3<f32>(c2) - vec3<f32>(c3) * vp, vec3<f32>(1e-6));
    return pow(num / den, vec3<f32>(1.0 / m1));
}

fn hlg_to_linear_ch(e: f32) -> f32 {
    let a = 0.17883277;
    let b = 0.28466892;
    let c = 0.55991073;
    if (e <= 0.5) {
        return (e * e) / 3.0;
    }
    return (exp((e - c) / a) + b) / 12.0;
}

fn hlg_to_linear(v: vec3<f32>) -> vec3<f32> {
    return vec3<f32>(hlg_to_linear_ch(v.x), hlg_to_linear_ch(v.y), hlg_to_linear_ch(v.z));
}

fn bt2020_to_bt709(c: vec3<f32>) -> vec3<f32> {
    let r =  1.6604910 * c.x - 0.5876411 * c.y - 0.0728499 * c.z;
    let g = -0.1245505 * c.x + 1.1328999 * c.y - 0.0083494 * c.z;
    let b = -0.0181508 * c.x - 0.1005789 * c.y + 1.1187297 * c.z;
    return max(vec3<f32>(r, g, b), vec3<f32>(0.0));
}

fn linear_to_srgb(c: vec3<f32>) -> vec3<f32> {
    let cl = clamp(c, vec3<f32>(0.0), vec3<f32>(1.0));
    let lo = cl * 12.92;
    let hi = 1.055 * pow(cl, vec3<f32>(1.0 / 2.4)) - 0.055;
    return select(hi, lo, cl <= vec3<f32>(0.0031308));
}

fn yuv_to_rgb(y_in: f32, u_in: f32, v_in: f32, full_range: u32, color_space: u32, color_trc: u32) -> vec3<f32> {
    var y = y_in;
    var u = u_in;
    var v = v_in;
    if (full_range == 0u) {
        y = (y - 16.0 / 255.0) * (255.0 / 219.0);
        u = u * (255.0 / 224.0);
        v = v * (255.0 / 224.0);
    }
    var rgb: vec3<f32>;
    if (color_space == 2u) {
        // BT.2020 NCL
        rgb = vec3<f32>(
            y + 1.4746 * v,
            y - 0.164553 * u - 0.571353 * v,
            y + 1.8814 * u
        );
    } else if (color_space == 1u) {
        // BT.601 (SD 480p/576p)
        rgb = vec3<f32>(
            y + 1.402 * v,
            y - 0.344136 * u - 0.714136 * v,
            y + 1.772 * u
        );
    } else {
        // BT.709 (HD)
        rgb = vec3<f32>(
            y + 1.5748 * v,
            y - 0.187324 * u - 0.468124 * v,
            y + 1.8556 * u
        );
    }
    rgb = clamp(rgb, vec3<f32>(0.0), vec3<f32>(1.0));
    if (color_trc == 1u) {
        var lin = pq_to_linear(rgb) * (10000.0 / 203.0);
        if (color_space == 2u) {
            lin = bt2020_to_bt709(lin);
        }
        let lum = max(dot(lin, vec3<f32>(0.2126, 0.7152, 0.0722)), 1e-6);
        let mapped_lum = lum * (1.0 + lum / 25.0) / (1.0 + lum);
        let tm = lin * (mapped_lum / lum);
        return linear_to_srgb(tm);
    } else if (color_trc == 2u) {
        var lin = hlg_to_linear(rgb) * 3.0;
        if (color_space == 2u) {
            lin = bt2020_to_bt709(lin);
        }
        let lum = max(dot(lin, vec3<f32>(0.2126, 0.7152, 0.0722)), 1e-6);
        let mapped_lum = lum * (1.0 + lum / 16.0) / (1.0 + lum);
        let tm = lin * (mapped_lum / lum);
        return linear_to_srgb(tm);
    }
    return rgb;
}
"#;

const YUV8_FS_WGSL: &str = r#"
@group(0) @binding(0) var<uniform> u: Params;
@group(0) @binding(1) var samp: sampler;
@group(0) @binding(2) var t_y: texture_2d<f32>;
@group(0) @binding(3) var t_u: texture_2d<f32>;
@group(0) @binding(4) var t_v: texture_2d<f32>;
@group(0) @binding(5) var t_cdef_y: texture_2d<u32>;
@group(0) @binding(6) var t_cdef_uv: texture_2d<u32>;

fn sample_f8(tex: texture_2d<f32>, c: vec2<i32>, mx: vec2<i32>, pmin: ptr<function, i32>, pmax: ptr<function, i32>) -> i32 {
    if (c.x < 0 || c.y < 0 || c.x > mx.x || c.y > mx.y) { return -32768; }
    let v = i32(round(textureLoad(tex, c, 0).r * 255.0));
    *pmin = min(*pmin, v);
    *pmax = max(*pmax, v);
    return v;
}

fn cdef_plane8(tex: texture_2d<f32>, pos: vec2<i32>, sz: vec2<i32>, cdef_m: vec4<u32>) -> f32 {
    let mx = sz - vec2<i32>(1, 1);
    let px = i32(round(textureLoad(tex, pos, 0).r * 255.0));
    let pri = i32(cdef_m.g);
    let sec = i32(cdef_m.b);
    if (pri == 0 && sec == 0) { return f32(px) / 255.0; }

    let dir = i32(cdef_m.r) & 7;
    let dp = (dir + 2) & 7;
    let dm = (dir + 6) & 7;
    let dmp = i32(cdef_m.a);
    let pt0 = 4 - (pri & 1);
    let pt1 = (pt0 & 3) | 2;
    let psh = u32(select(0, max(0, dmp - ulog2_u8(pri)), pri != 0));
    let ssh = u32(select(0, max(0, dmp - ulog2_u8(sec)), sec != 0));

    var pmin = px;
    var pmax = px;
    var sum = 0;
    if (pri != 0) {
        let o0 = off_k0(dir);
        let o1 = off_k1(dir);
        let p0 = sample_f8(tex, pos + o0, mx, &pmin, &pmax);
        let p1 = sample_f8(tex, pos - o0, mx, &pmin, &pmax);
        if (p0 >= 0) { sum += pt0 * constrain16(p0 - px, pri, psh); }
        if (p1 >= 0) { sum += pt0 * constrain16(p1 - px, pri, psh); }
        let p2 = sample_f8(tex, pos + o1, mx, &pmin, &pmax);
        let p3 = sample_f8(tex, pos - o1, mx, &pmin, &pmax);
        if (p2 >= 0) { sum += pt1 * constrain16(p2 - px, pri, psh); }
        if (p3 >= 0) { sum += pt1 * constrain16(p3 - px, pri, psh); }
    }
    if (sec != 0) {
        let a0 = off_k0(dp);
        let b0 = off_k0(dm);
        let s0 = sample_f8(tex, pos + a0, mx, &pmin, &pmax);
        let s1 = sample_f8(tex, pos - a0, mx, &pmin, &pmax);
        let s2 = sample_f8(tex, pos + b0, mx, &pmin, &pmax);
        let s3 = sample_f8(tex, pos - b0, mx, &pmin, &pmax);
        if (s0 >= 0) { sum += 2 * constrain16(s0 - px, sec, ssh); }
        if (s1 >= 0) { sum += 2 * constrain16(s1 - px, sec, ssh); }
        if (s2 >= 0) { sum += 2 * constrain16(s2 - px, sec, ssh); }
        if (s3 >= 0) { sum += 2 * constrain16(s3 - px, sec, ssh); }

        let a1 = off_k1(dp);
        let b1 = off_k1(dm);
        let s4 = sample_f8(tex, pos + a1, mx, &pmin, &pmax);
        let s5 = sample_f8(tex, pos - a1, mx, &pmin, &pmax);
        let s6 = sample_f8(tex, pos + b1, mx, &pmin, &pmax);
        let s7 = sample_f8(tex, pos - b1, mx, &pmin, &pmax);
        if (s4 >= 0) { sum += constrain16(s4 - px, sec, ssh); }
        if (s5 >= 0) { sum += constrain16(s5 - px, sec, ssh); }
        if (s6 >= 0) { sum += constrain16(s6 - px, sec, ssh); }
        if (s7 >= 0) { sum += constrain16(s7 - px, sec, ssh); }
    }
    let bias = select(8, 7, sum < 0);
    return f32(clamp(px + ((bias + sum) >> 4u), pmin, pmax)) / 255.0;
}

@fragment
fn fs(in: VsOut) -> @location(0) vec4<f32> {
    let ruv = rotate_uv(in.uv, u.rotation_quad);
    let uv_y = ruv * u.uv_scale_y;
    let uv_c = ruv * u.uv_scale_uv;
    let yp = clamp(vec2<i32>(ruv * vec2<f32>(u.y_size)), vec2<i32>(0, 0), u.y_size - vec2<i32>(1, 1));
    var y: f32;
    var cb: f32;
    var cr: f32;
    if (u.apply_cdef != 0u) {
        let blk = yp >> vec2<u32>(3u, 3u);
        let my = textureLoad(t_cdef_y, blk, 0);
        let muv = textureLoad(t_cdef_uv, blk, 0);
        if (my.g != 0u || my.b != 0u) {
            y = cdef_plane8(t_y, yp, u.y_size, my);
        } else {
            y = textureSampleLevel(t_y, samp, uv_y, 0.0).r;
        }
        if (muv.g != 0u || muv.b != 0u) {
            let uvp = clamp(vec2<i32>(in.uv * vec2<f32>(u.uv_size)), vec2<i32>(0, 0), u.uv_size - vec2<i32>(1, 1));
            cb = cdef_plane8(t_u, uvp, u.uv_size, muv) - 0.5;
            cr = cdef_plane8(t_v, uvp, u.uv_size, muv) - 0.5;
        } else {
            cb = textureSampleLevel(t_u, samp, uv_c, 0.0).r - 0.5;
            cr = textureSampleLevel(t_v, samp, uv_c, 0.0).r - 0.5;
        }
    } else {
        y = textureSampleLevel(t_y, samp, uv_y, 0.0).r;
        if (u.semiplanar != 0u) {
            let ch = textureSampleLevel(t_u, samp, uv_c, 0.0).rg;
            cb = ch.x - 0.5;
            cr = ch.y - 0.5;
        } else {
            cb = textureSampleLevel(t_u, samp, uv_c, 0.0).r - 0.5;
            cr = textureSampleLevel(t_v, samp, uv_c, 0.0).r - 0.5;
        }
    }
    if (u.grain_amp > 0.0) {
        y = clamp(y + gpu_grain(yp, y, u.grain_seed, u.grain_amp), 0.0, 1.0);
    }
    return vec4<f32>(yuv_to_rgb(y, cb, cr, u.full_range, u.color_space, u.color_trc), 1.0);
}
"#;

const YUV10_FS_WGSL: &str = r#"
@group(0) @binding(0) var<uniform> u: Params;
@group(0) @binding(1) var samp: sampler;
@group(0) @binding(2) var t_y: texture_2d<u32>;
@group(0) @binding(3) var t_u: texture_2d<u32>;
@group(0) @binding(4) var t_v: texture_2d<u32>;
@group(0) @binding(5) var t_cdef_y: texture_2d<u32>;
@group(0) @binding(6) var t_cdef_uv: texture_2d<u32>;

fn sample_u16(tex: texture_2d<u32>, c: vec2<i32>, mx: vec2<i32>, pmin: ptr<function, i32>, pmax: ptr<function, i32>) -> i32 {
    if (c.x < 0 || c.y < 0 || c.x > mx.x || c.y > mx.y) { return -32768; }
    let v = i32(textureLoad(tex, c, 0).r);
    *pmin = min(*pmin, v);
    *pmax = max(*pmax, v);
    return v;
}

fn cdef_plane16(tex: texture_2d<u32>, pos: vec2<i32>, sz: vec2<i32>, cdef_m: vec4<u32>) -> f32 {
    let mx = sz - vec2<i32>(1, 1);
    let px = i32(textureLoad(tex, pos, 0).r);
    let pri = i32(cdef_m.g);
    let sec = i32(cdef_m.b);
    if (pri == 0 && sec == 0) { return f32(px) / u.max_val; }

    let dir = i32(cdef_m.r) & 7;
    let dp = (dir + 2) & 7;
    let dm = (dir + 6) & 7;
    let dmp = i32(cdef_m.a);
    let pt0 = 4 - ((pri >> u.bd_shift) & 1);
    let pt1 = (pt0 & 3) | 2;
    let psh = u32(select(0, max(0, dmp - ulog2_u8(pri)), pri != 0));
    let ssh = u32(select(0, max(0, dmp - ulog2_u8(sec)), sec != 0));

    var pmin = px;
    var pmax = px;
    var sum = 0;
    if (pri != 0) {
        let o0 = off_k0(dir);
        let o1 = off_k1(dir);
        let p0 = sample_u16(tex, pos + o0, mx, &pmin, &pmax);
        let p1 = sample_u16(tex, pos - o0, mx, &pmin, &pmax);
        if (p0 >= 0) { sum += pt0 * constrain16(p0 - px, pri, psh); }
        if (p1 >= 0) { sum += pt0 * constrain16(p1 - px, pri, psh); }
        let p2 = sample_u16(tex, pos + o1, mx, &pmin, &pmax);
        let p3 = sample_u16(tex, pos - o1, mx, &pmin, &pmax);
        if (p2 >= 0) { sum += pt1 * constrain16(p2 - px, pri, psh); }
        if (p3 >= 0) { sum += pt1 * constrain16(p3 - px, pri, psh); }
    }
    if (sec != 0) {
        let a0 = off_k0(dp);
        let b0 = off_k0(dm);
        let s0 = sample_u16(tex, pos + a0, mx, &pmin, &pmax);
        let s1 = sample_u16(tex, pos - a0, mx, &pmin, &pmax);
        let s2 = sample_u16(tex, pos + b0, mx, &pmin, &pmax);
        let s3 = sample_u16(tex, pos - b0, mx, &pmin, &pmax);
        if (s0 >= 0) { sum += 2 * constrain16(s0 - px, sec, ssh); }
        if (s1 >= 0) { sum += 2 * constrain16(s1 - px, sec, ssh); }
        if (s2 >= 0) { sum += 2 * constrain16(s2 - px, sec, ssh); }
        if (s3 >= 0) { sum += 2 * constrain16(s3 - px, sec, ssh); }

        let a1 = off_k1(dp);
        let b1 = off_k1(dm);
        let s4 = sample_u16(tex, pos + a1, mx, &pmin, &pmax);
        let s5 = sample_u16(tex, pos - a1, mx, &pmin, &pmax);
        let s6 = sample_u16(tex, pos + b1, mx, &pmin, &pmax);
        let s7 = sample_u16(tex, pos - b1, mx, &pmin, &pmax);
        if (s4 >= 0) { sum += constrain16(s4 - px, sec, ssh); }
        if (s5 >= 0) { sum += constrain16(s5 - px, sec, ssh); }
        if (s6 >= 0) { sum += constrain16(s6 - px, sec, ssh); }
        if (s7 >= 0) { sum += constrain16(s7 - px, sec, ssh); }
    }
    let bias = select(8, 7, sum < 0);
    return f32(clamp(px + ((bias + sum) >> 4u), pmin, pmax)) / u.max_val;
}

fn sample_bilinear_u16(tex: texture_2d<u32>, uv: vec2<f32>, sz: vec2<i32>, sh: u32) -> f32 {
    let fc = uv * vec2<f32>(sz) - 0.5;
    let p0 = clamp(vec2<i32>(floor(fc)), vec2<i32>(0, 0), sz - vec2<i32>(1, 1));
    let p1 = min(p0 + vec2<i32>(1, 1), sz - vec2<i32>(1, 1));
    let f = clamp(fract(fc), vec2<f32>(0.0), vec2<f32>(1.0));
    let s00 = f32(textureLoad(tex, p0, 0).r >> sh);
    let s10 = f32(textureLoad(tex, vec2<i32>(p1.x, p0.y), 0).r >> sh);
    let s01 = f32(textureLoad(tex, vec2<i32>(p0.x, p1.y), 0).r >> sh);
    let s11 = f32(textureLoad(tex, p1, 0).r >> sh);
    return mix(mix(s00, s10, f.x), mix(s01, s11, f.x), f.y) / u.max_val;
}

fn sample_bilinear_uv16(tex: texture_2d<u32>, uv: vec2<f32>, sz: vec2<i32>, sh: u32) -> vec2<f32> {
    let fc = uv * vec2<f32>(sz) - 0.5;
    let p0 = clamp(vec2<i32>(floor(fc)), vec2<i32>(0, 0), sz - vec2<i32>(1, 1));
    let p1 = min(p0 + vec2<i32>(1, 1), sz - vec2<i32>(1, 1));
    let f = clamp(fract(fc), vec2<f32>(0.0), vec2<f32>(1.0));
    let s00 = vec2<f32>(textureLoad(tex, p0, 0).rg >> vec2<u32>(sh, sh));
    let s10 = vec2<f32>(textureLoad(tex, vec2<i32>(p1.x, p0.y), 0).rg >> vec2<u32>(sh, sh));
    let s01 = vec2<f32>(textureLoad(tex, vec2<i32>(p0.x, p1.y), 0).rg >> vec2<u32>(sh, sh));
    let s11 = vec2<f32>(textureLoad(tex, p1, 0).rg >> vec2<u32>(sh, sh));
    return mix(mix(s00, s10, f.x), mix(s01, s11, f.x), f.y) / u.max_val;
}

@fragment
fn fs(in: VsOut) -> @location(0) vec4<f32> {
    let ruv = rotate_uv(in.uv, u.rotation_quad);
    let yp = clamp(vec2<i32>(ruv * vec2<f32>(u.y_size)), vec2<i32>(0, 0), u.y_size - vec2<i32>(1, 1));
    let sh = u.sample_shift;
    var y: f32;
    var cb: f32;
    var cr: f32;
    if (u.apply_cdef != 0u) {
        let blk = yp >> vec2<u32>(3u, 3u);
        let my = textureLoad(t_cdef_y, blk, 0);
        let muv = textureLoad(t_cdef_uv, blk, 0);
        if (my.g != 0u || my.b != 0u) {
            y = cdef_plane16(t_y, yp, u.y_size, my);
        } else {
            y = f32(textureLoad(t_y, yp, 0).r) / u.max_val;
        }
        if (muv.g != 0u || muv.b != 0u) {
            let uvp = clamp(vec2<i32>(ruv * vec2<f32>(u.uv_size)), vec2<i32>(0, 0), u.uv_size - vec2<i32>(1, 1));
            cb = cdef_plane16(t_u, uvp, u.uv_size, muv) - 0.5;
            cr = cdef_plane16(t_v, uvp, u.uv_size, muv) - 0.5;
        } else {
            cb = sample_bilinear_u16(t_u, ruv, u.uv_size, sh) - 0.5;
            cr = sample_bilinear_u16(t_v, ruv, u.uv_size, sh) - 0.5;
        }
    } else {
        y = f32(textureLoad(t_y, yp, 0).r >> sh) / u.max_val;
        if (u.semiplanar != 0u) {
            let ch = sample_bilinear_uv16(t_u, ruv, u.uv_size, sh);
            cb = ch.x - 0.5;
            cr = ch.y - 0.5;
        } else {
            cb = sample_bilinear_u16(t_u, ruv, u.uv_size, sh) - 0.5;
            cr = sample_bilinear_u16(t_v, ruv, u.uv_size, sh) - 0.5;
        }
    }
    if (u.grain_amp > 0.0) {
        y = clamp(y + gpu_grain(yp, y, u.grain_seed, u.grain_amp), 0.0, 1.0);
    }
    return vec4<f32>(yuv_to_rgb(y, cb, cr, u.full_range, u.color_space, u.color_trc), 1.0);
}
"#;

const RGBA_OPAQUE_WGSL: &str = r#"
struct VsOut {
    @builtin(position) pos: vec4<f32>,
    @location(0) uv: vec2<f32>,
};

@group(0) @binding(0) var samp: sampler;
@group(0) @binding(1) var tex: texture_2d<f32>;

@vertex
fn vs(@builtin(vertex_index) vi: u32) -> VsOut {
    let c = vec2<f32>(f32((vi << 1u) & 2u), f32(vi & 2u));
    var out: VsOut;
    out.pos = vec4<f32>(c.x * 2.0 - 1.0, 1.0 - c.y * 2.0, 0.0, 1.0);
    out.uv = c;
    return out;
}

@vertex
fn vs_rot90(@builtin(vertex_index) vi: u32) -> VsOut {
    let c = vec2<f32>(f32((vi << 1u) & 2u), f32(vi & 2u));
    var out: VsOut;
    out.pos = vec4<f32>(c.x * 2.0 - 1.0, 1.0 - c.y * 2.0, 0.0, 1.0);
    out.uv = vec2<f32>(c.y, 1.0 - c.x);
    return out;
}

@vertex
fn vs_rot180(@builtin(vertex_index) vi: u32) -> VsOut {
    let c = vec2<f32>(f32((vi << 1u) & 2u), f32(vi & 2u));
    var out: VsOut;
    out.pos = vec4<f32>(c.x * 2.0 - 1.0, 1.0 - c.y * 2.0, 0.0, 1.0);
    out.uv = vec2<f32>(1.0 - c.x, 1.0 - c.y);
    return out;
}

@vertex
fn vs_rot270(@builtin(vertex_index) vi: u32) -> VsOut {
    let c = vec2<f32>(f32((vi << 1u) & 2u), f32(vi & 2u));
    var out: VsOut;
    out.pos = vec4<f32>(c.x * 2.0 - 1.0, 1.0 - c.y * 2.0, 0.0, 1.0);
    out.uv = vec2<f32>(1.0 - c.y, c.x);
    return out;
}

@fragment
fn fs(in: VsOut) -> @location(0) vec4<f32> {
    let c = textureSampleLevel(tex, samp, in.uv, 0.0);
    return vec4<f32>(c.rgb, 1.0);
}
"#;

const RGBA_HDR_PQ_WGSL: &str = r#"
struct VsOut {
    @builtin(position) pos: vec4<f32>,
    @location(0) uv: vec2<f32>,
};

@group(0) @binding(0) var samp: sampler;
@group(0) @binding(1) var tex: texture_2d<f32>;

@vertex
fn vs(@builtin(vertex_index) vi: u32) -> VsOut {
    let c = vec2<f32>(f32((vi << 1u) & 2u), f32(vi & 2u));
    var out: VsOut;
    out.pos = vec4<f32>(c.x * 2.0 - 1.0, 1.0 - c.y * 2.0, 0.0, 1.0);
    out.uv = c;
    return out;
}

@vertex
fn vs_rot90(@builtin(vertex_index) vi: u32) -> VsOut {
    let c = vec2<f32>(f32((vi << 1u) & 2u), f32(vi & 2u));
    var out: VsOut;
    out.pos = vec4<f32>(c.x * 2.0 - 1.0, 1.0 - c.y * 2.0, 0.0, 1.0);
    out.uv = vec2<f32>(c.y, 1.0 - c.x);
    return out;
}

@vertex
fn vs_rot180(@builtin(vertex_index) vi: u32) -> VsOut {
    let c = vec2<f32>(f32((vi << 1u) & 2u), f32(vi & 2u));
    var out: VsOut;
    out.pos = vec4<f32>(c.x * 2.0 - 1.0, 1.0 - c.y * 2.0, 0.0, 1.0);
    out.uv = vec2<f32>(1.0 - c.x, 1.0 - c.y);
    return out;
}

@vertex
fn vs_rot270(@builtin(vertex_index) vi: u32) -> VsOut {
    let c = vec2<f32>(f32((vi << 1u) & 2u), f32(vi & 2u));
    var out: VsOut;
    out.pos = vec4<f32>(c.x * 2.0 - 1.0, 1.0 - c.y * 2.0, 0.0, 1.0);
    out.uv = vec2<f32>(1.0 - c.y, c.x);
    return out;
}

fn pq_to_linear(v: vec3<f32>) -> vec3<f32> {
    let m1 = 0.1593017578125;
    let m2 = 78.84375;
    let c1 = 0.8359375;
    let c2 = 18.8515625;
    let c3 = 18.6875;
    let vp = pow(max(v, vec3<f32>(0.0)), vec3<f32>(1.0 / m2));
    let num = max(vp - vec3<f32>(c1), vec3<f32>(0.0));
    let den = max(vec3<f32>(c2) - vec3<f32>(c3) * vp, vec3<f32>(1e-6));
    return pow(num / den, vec3<f32>(1.0 / m1));
}

fn bt2020_to_bt709(c: vec3<f32>) -> vec3<f32> {
    let r =  1.6604910 * c.x - 0.5876411 * c.y - 0.0728499 * c.z;
    let g = -0.1245505 * c.x + 1.1328999 * c.y - 0.0083494 * c.z;
    let b = -0.0181508 * c.x - 0.1005789 * c.y + 1.1187297 * c.z;
    return max(vec3<f32>(r, g, b), vec3<f32>(0.0));
}

fn linear_to_srgb(c: vec3<f32>) -> vec3<f32> {
    let cl = clamp(c, vec3<f32>(0.0), vec3<f32>(1.0));
    let lo = cl * 12.92;
    let hi = 1.055 * pow(cl, vec3<f32>(1.0 / 2.4)) - 0.055;
    return select(hi, lo, cl <= vec3<f32>(0.0031308));
}

@fragment
fn fs(in: VsOut) -> @location(0) vec4<f32> {
    let pq = textureSampleLevel(tex, samp, in.uv, 0.0).rgb;
    let lin = bt2020_to_bt709(pq_to_linear(pq) * (10000.0 / 203.0));
    let lum = max(dot(lin, vec3<f32>(0.2126, 0.7152, 0.0722)), 1e-6);
    let mapped_lum = lum * (1.0 + lum / 16.0) / (1.0 + lum);
    let tm = lin * (mapped_lum / lum);
    return vec4<f32>(linear_to_srgb(tm), 1.0);
}
"#;

const SUB_WGSL: &str = r#"
struct VsOut {
    @builtin(position) pos: vec4<f32>,
    @location(0) uv: vec2<f32>,
};

@group(0) @binding(0) var samp: sampler;
@group(0) @binding(1) var tex: texture_2d<f32>;

@vertex
fn vs(@builtin(vertex_index) vi: u32) -> VsOut {
    let c = vec2<f32>(f32((vi << 1u) & 2u), f32(vi & 2u));
    var out: VsOut;
    out.pos = vec4<f32>(c.x * 2.0 - 1.0, 1.0 - c.y * 2.0, 0.0, 1.0);
    out.uv = c;
    return out;
}

@fragment
fn fs(in: VsOut) -> @location(0) vec4<f32> {
    return textureSampleLevel(tex, samp, in.uv, 0.0);
}
"#;

#[repr(C)]
#[derive(Clone, Copy)]
struct UniformData {
    uv_scale_y: [f32; 2],
    uv_scale_uv: [f32; 2],
    y_size: [i32; 2],
    uv_size: [i32; 2],
    apply_cdef: u32,
    grain_seed: u32,
    grain_amp: f32,
    bt2020: u32,
    full_range: u32,
    semiplanar: u32,
    max_val: f32,
    bd_shift: u32,
    sample_shift: u32,
    color_space: u32,
    color_trc: u32,
    rotation_quad: u32,
}

impl UniformData {
    fn to_bytes(self) -> [u8; 80] {
        let words: [[u8; 4]; 20] = [
            self.uv_scale_y[0].to_le_bytes(),
            self.uv_scale_y[1].to_le_bytes(),
            self.uv_scale_uv[0].to_le_bytes(),
            self.uv_scale_uv[1].to_le_bytes(),
            self.y_size[0].to_le_bytes(),
            self.y_size[1].to_le_bytes(),
            self.uv_size[0].to_le_bytes(),
            self.uv_size[1].to_le_bytes(),
            self.apply_cdef.to_le_bytes(),
            self.grain_seed.to_le_bytes(),
            self.grain_amp.to_le_bytes(),
            self.bt2020.to_le_bytes(),
            self.full_range.to_le_bytes(),
            self.semiplanar.to_le_bytes(),
            self.max_val.to_le_bytes(),
            self.bd_shift.to_le_bytes(),
            self.sample_shift.to_le_bytes(),
            self.color_space.to_le_bytes(),
            self.color_trc.to_le_bytes(),
            self.rotation_quad.to_le_bytes(),
        ];
        let mut out = [0u8; 80];
        for (i, w) in words.into_iter().enumerate() {
            out[i * 4..i * 4 + 4].copy_from_slice(&w);
        }
        out
    }
}

use std::cell::RefCell;
use std::sync::atomic::{AtomicU64, Ordering};

static NEXT_TEX_SLOT_ID: AtomicU64 = AtomicU64::new(1);

struct TexSlot {
    id: u64,
    tex: wgpu::Texture,
    view: wgpu::TextureView,
    w: u32,
    h: u32,
    format: wgpu::TextureFormat,
}

impl TexSlot {
    fn new(device: &wgpu::Device, label: &str, w: u32, h: u32, format: wgpu::TextureFormat, usage: wgpu::TextureUsages) -> Self {
        let tex = device.create_texture(&wgpu::TextureDescriptor {
            label: Some(label),
            size: wgpu::Extent3d { width: w.max(1), height: h.max(1), depth_or_array_layers: 1 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format,
            usage,
            view_formats: &[],
        });
        let view = tex.create_view(&wgpu::TextureViewDescriptor::default());
        Self { id: NEXT_TEX_SLOT_ID.fetch_add(1, Ordering::Relaxed), tex, view, w: w.max(1), h: h.max(1), format }
    }

    fn ensure<'a>(
        slot: &'a mut Option<Self>,
        device: &wgpu::Device,
        label: &str,
        w: u32,
        h: u32,
        format: wgpu::TextureFormat,
        usage: wgpu::TextureUsages,
    ) -> &'a wgpu::Texture {
        let w = w.max(1);
        let h = h.max(1);
        let need = slot.as_ref().is_none_or(|s| s.w != w || s.h != h || s.format != format);
        if need {
            *slot = Some(Self::new(device, label, w, h, format, usage));
        }
        &slot.as_ref().unwrap().tex
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum UploadedMode {
    Yuv8,
    Yuv10,
}

/// Triple-buffered `wgpu::Texture` output ring (`Rgba8Unorm`) so the UI compositor can sample
/// frame `N-1` safely while the video thread renders frame `N`.
pub struct OutputRing {
    textures: Vec<(wgpu::Texture, wgpu::TextureView)>,
    w: u32,
    h: u32,
    idx: usize,
}

impl OutputRing {
    pub fn new() -> Self {
        Self { textures: Vec::new(), w: 0, h: 0, idx: 0 }
    }

    pub fn next_target(&mut self, device: &wgpu::Device, w: u32, h: u32) -> (&wgpu::Texture, &wgpu::TextureView) {
        let w = w.max(1);
        let h = h.max(1);
        if self.textures.is_empty() || (self.w, self.h) != (w, h) {
            self.textures.clear();
            // Triple-buffer up to 1080p everywhere (safe for 2-slot FIFO without reusing the
            // texture currently displayed on screen); drop to double-buffer only for 4K UHD on iOS
            // to stay comfortably inside the 4 GB Jetsam budget.
            let is_uhd = u64::from(w) * u64::from(h) > 2_500_000;
            let slots = if cfg!(target_os = "ios") && is_uhd { 2 } else { 3 };
            for _ in 0..slots {
                let tex = device.create_texture(&wgpu::TextureDescriptor {
                    label: Some("video-out-ring"),
                    size: wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
                    mip_level_count: 1,
                    sample_count: 1,
                    dimension: wgpu::TextureDimension::D2,
                    format: wgpu::TextureFormat::Rgba8Unorm,
                    usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_SRC,
                    view_formats: &[],
                });
                let view = tex.create_view(&wgpu::TextureViewDescriptor::default());
                self.textures.push((tex, view));
            }
            self.w = w;
            self.h = h;
            self.idx = 0;
        } else {
            self.idx = (self.idx + 1) % self.textures.len();
        }
        let pair = &self.textures[self.idx];
        (&pair.0, &pair.1)
    }
}

impl Default for OutputRing {
    fn default() -> Self {
        Self::new()
    }
}

pub struct VideoWgpu {
    device: wgpu::Device,
    queue: wgpu::Queue,
    sampler: wgpu::Sampler,
    uniform_buf: wgpu::Buffer,
    tex_bgl: wgpu::BindGroupLayout,
    yuv8_pipe: wgpu::RenderPipeline,
    yuv10_pipe: wgpu::RenderPipeline,
    rgba_opaque_pipes: [wgpu::RenderPipeline; 4],
    rgba_hdr_pq_pipes: [wgpu::RenderPipeline; 4],
    sub_pipe: wgpu::RenderPipeline,

    // Persistent plane textures (reallocated only when dimensions/format change).
    y8: Option<TexSlot>,
    u8: Option<TexSlot>,
    v8: Option<TexSlot>,
    y16: Option<TexSlot>,
    u16: Option<TexSlot>,
    v16: Option<TexSlot>,
    cdef_y: Option<TexSlot>,
    cdef_uv: Option<TexSlot>,
    sub_tex: Option<TexSlot>,
    sub_bg: Option<wgpu::BindGroup>,
    /// Normalized `[x, y, w, h]` (in `0..=1` of the output video target) for tight-cropped subtitle compositing.
    sub_norm_rect: [f32; 4],
    sub_visible: bool,
    rotation_quad: u32,

    // Fallback 1x1 dummy views so semi-planar paths always bind valid unused slots.
    dummy_f8: TexSlot,
    dummy_u16: TexSlot,
    dummy_cdef: TexSlot,

    // Cached YUV bind group keyed by `(mode, y_id, u_id, v_id, cy_id, cuv_id)` so steady-state
    // 24–60 FPS video playback allocates zero `wgpu::BindGroup`s per frame.
    cached_yuv_bg: RefCell<Option<((UploadedMode, u64, u64, u64, u64, u64), wgpu::BindGroup)>>,
    // Cached external zero-copy bind groups keyed by `(surface_key, is_u16_int)` (`<= 16` pooled
    // VideoToolbox IOSurfaces) so steady-state HW playback allocates zero `wgpu::BindGroup`s.
    ext_bg_cache: Vec<((u64, bool), wgpu::BindGroup)>,
    // Last 80-byte uniform payload written to `uniform_buf` (skips redundant `queue.write_buffer`
    // staging allocations when resolution/color metadata is unchanged between frames).
    last_uniform_bytes: RefCell<Option<[u8; 80]>>,

    // Staging readback buffer (used when RTX CUDA is active or in unit tests).
    readback_buf: Option<(wgpu::Buffer, u64)>,

    // Metadata for the currently uploaded YUV frame.
    mode: Option<UploadedMode>,
    uniform_state: UniformData,
}

fn pipeline_for_vs(
    device: &wgpu::Device,
    label: &str,
    layout: &wgpu::PipelineLayout,
    shader: &wgpu::ShaderModule,
    vs_entry: &str,
    blend: Option<wgpu::BlendState>,
) -> wgpu::RenderPipeline {
    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some(label),
        layout: Some(layout),
        vertex: wgpu::VertexState {
            module: shader,
            entry_point: Some(vs_entry),
            buffers: &[],
            compilation_options: Default::default(),
        },
        primitive: wgpu::PrimitiveState::default(),
        depth_stencil: None,
        multisample: wgpu::MultisampleState::default(),
        fragment: Some(wgpu::FragmentState {
            module: shader,
            entry_point: Some("fs"),
            targets: &[Some(wgpu::ColorTargetState {
                format: wgpu::TextureFormat::Rgba8Unorm,
                blend,
                write_mask: wgpu::ColorWrites::ALL,
            })],
            compilation_options: Default::default(),
        }),
        multiview_mask: None,
        cache: None,
    })
}

impl VideoWgpu {
    pub fn new(device: wgpu::Device, queue: wgpu::Queue) -> Self {
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("video-linear"),
            address_mode_u: wgpu::AddressMode::ClampToEdge,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        let uniform_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("video-uniforms"),
            size: 80,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });

        let make_yuv_bgl = |sample_float: bool| {
            let st = if sample_float {
                wgpu::TextureSampleType::Float { filterable: true }
            } else {
                wgpu::TextureSampleType::Uint
            };
            let tex_entry = |binding: u32, sample_type: wgpu::TextureSampleType| wgpu::BindGroupLayoutEntry {
                binding,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Texture {
                    sample_type,
                    view_dimension: wgpu::TextureViewDimension::D2,
                    multisampled: false,
                },
                count: None,
            };
            device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some("video-yuv-bgl"),
                entries: &[
                    wgpu::BindGroupLayoutEntry {
                        binding: 0,
                        visibility: wgpu::ShaderStages::FRAGMENT,
                        ty: wgpu::BindingType::Buffer {
                            ty: wgpu::BufferBindingType::Uniform,
                            has_dynamic_offset: false,
                            min_binding_size: None,
                        },
                        count: None,
                    },
                    wgpu::BindGroupLayoutEntry {
                        binding: 1,
                        visibility: wgpu::ShaderStages::FRAGMENT,
                        ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                        count: None,
                    },
                    tex_entry(2, st),
                    tex_entry(3, st),
                    tex_entry(4, st),
                    tex_entry(5, wgpu::TextureSampleType::Uint),
                    tex_entry(6, wgpu::TextureSampleType::Uint),
                ],
            })
        };

        let yuv8_bgl = make_yuv_bgl(true);
        let yuv10_bgl = make_yuv_bgl(false);
        let tex_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("video-tex-bgl"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
            ],
        });

        let yuv8_src = format!("{QUAD_VS_WGSL}\n{YUV_UNIFORMS_WGSL}\n{YUV8_FS_WGSL}");
        let yuv10_src = format!("{QUAD_VS_WGSL}\n{YUV_UNIFORMS_WGSL}\n{YUV10_FS_WGSL}");

        let yuv8_mod = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("video-yuv8"),
            source: wgpu::ShaderSource::Wgsl(yuv8_src.into()),
        });
        let yuv10_mod = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("video-yuv10"),
            source: wgpu::ShaderSource::Wgsl(yuv10_src.into()),
        });
        let rgba_mod = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("video-rgba-opaque"),
            source: wgpu::ShaderSource::Wgsl(RGBA_OPAQUE_WGSL.into()),
        });
        let rgba_hdr_mod = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("video-rgba-hdr-pq"),
            source: wgpu::ShaderSource::Wgsl(RGBA_HDR_PQ_WGSL.into()),
        });
        let sub_mod = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("video-sub"),
            source: wgpu::ShaderSource::Wgsl(SUB_WGSL.into()),
        });

        let yuv8_pl = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("yuv8-pl"),
            bind_group_layouts: &[Some(&yuv8_bgl)],
            immediate_size: 0,
        });
        let yuv10_pl = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("yuv10-pl"),
            bind_group_layouts: &[Some(&yuv10_bgl)],
            immediate_size: 0,
        });
        let tex_pl = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("tex-pl"),
            bind_group_layouts: &[Some(&tex_bgl)],
            immediate_size: 0,
        });

        let yuv8_pipe = pipeline_for_vs(&device, "yuv8-pipe", &yuv8_pl, &yuv8_mod, "vs", None);
        let yuv10_pipe = pipeline_for_vs(&device, "yuv10-pipe", &yuv10_pl, &yuv10_mod, "vs", None);
        let rgba_opaque_pipes = [
            pipeline_for_vs(&device, "rgba-opaque-0", &tex_pl, &rgba_mod, "vs", None),
            pipeline_for_vs(&device, "rgba-opaque-90", &tex_pl, &rgba_mod, "vs_rot90", None),
            pipeline_for_vs(&device, "rgba-opaque-180", &tex_pl, &rgba_mod, "vs_rot180", None),
            pipeline_for_vs(&device, "rgba-opaque-270", &tex_pl, &rgba_mod, "vs_rot270", None),
        ];
        let rgba_hdr_pq_pipes = [
            pipeline_for_vs(&device, "rgba-hdr-pq-0", &tex_pl, &rgba_hdr_mod, "vs", None),
            pipeline_for_vs(&device, "rgba-hdr-pq-90", &tex_pl, &rgba_hdr_mod, "vs_rot90", None),
            pipeline_for_vs(&device, "rgba-hdr-pq-180", &tex_pl, &rgba_hdr_mod, "vs_rot180", None),
            pipeline_for_vs(&device, "rgba-hdr-pq-270", &tex_pl, &rgba_hdr_mod, "vs_rot270", None),
        ];
        let sub_pipe = pipeline_for_vs(&device, "sub-pipe", &tex_pl, &sub_mod, "vs", Some(wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING));

        let usage = wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST;
        let dummy_f8 = TexSlot::new(&device, "dummy-f8", 1, 1, wgpu::TextureFormat::R8Unorm, usage);
        let dummy_u16 = TexSlot::new(&device, "dummy-u16", 1, 1, wgpu::TextureFormat::R16Uint, usage);
        let dummy_cdef = TexSlot::new(&device, "dummy-cdef", 1, 1, wgpu::TextureFormat::Rgba8Uint, usage);

        Self {
            device,
            queue,
            sampler,
            uniform_buf,
            tex_bgl,
            yuv8_pipe,
            yuv10_pipe,
            rgba_opaque_pipes,
            rgba_hdr_pq_pipes,
            sub_pipe,
            y8: None,
            u8: None,
            v8: None,
            y16: None,
            u16: None,
            v16: None,
            cdef_y: None,
            cdef_uv: None,
            sub_tex: None,
            sub_bg: None,
            sub_norm_rect: [0.0, 0.0, 1.0, 1.0],
            sub_visible: false,
            rotation_quad: 0,
            dummy_f8,
            dummy_u16,
            dummy_cdef,
            cached_yuv_bg: RefCell::new(None),
            ext_bg_cache: Vec::with_capacity(16),
            last_uniform_bytes: RefCell::new(None),
            readback_buf: None,
            mode: None,
            uniform_state: UniformData {
                uv_scale_y: [1.0, 1.0],
                uv_scale_uv: [1.0, 1.0],
                y_size: [1, 1],
                uv_size: [1, 1],
                apply_cdef: 0,
                grain_seed: 0,
                grain_amp: 0.0,
                bt2020: 0,
                full_range: 0,
                semiplanar: 0,
                max_val: 1023.0,
                bd_shift: 2,
                sample_shift: 0,
                color_space: 0,
                color_trc: 0,
                rotation_quad: 0,
            },
        }
    }

    pub fn set_rotation_deg(&mut self, deg: u16) {
        self.rotation_quad = match (deg % 360) / 90 {
            1 => 1,
            2 => 2,
            3 => 3,
            _ => 0,
        };
        self.uniform_state.rotation_quad = self.rotation_quad;
    }

    #[cfg(not(target_arch = "arm"))]
    pub fn upload_av1(&mut self, f: &Av1Frame, color_trc: u8) {
        let Some((y, u, v, y_stride_px, uv_stride_px)) = f.planes() else {
            return;
        };
        let w = f.width();
        let h = f.height();
        let (uv_w, uv_h) = f.uv_size();
        let bpc = f.bpc();
        let (grain_seed, grain_amp) = f.grain();
        let cdef = f.cdef_meta();

        let apply_cdef = if let Some((cy, cuv, (cw, ch))) = cdef {
            let usage = wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST;
            let ty = TexSlot::ensure(&mut self.cdef_y, &self.device, "cdef-y", cw, ch, wgpu::TextureFormat::Rgba8Uint, usage);
            Self::write_2d(&self.queue, ty, cy, cw, ch, cw * 4, cw * 4);
            let tuv = TexSlot::ensure(&mut self.cdef_uv, &self.device, "cdef-uv", cw, ch, wgpu::TextureFormat::Rgba8Uint, usage);
            Self::write_2d(&self.queue, tuv, cuv, cw, ch, cw * 4, cw * 4);
            1u32
        } else {
            0u32
        };

        let cs = if f.is_bt2020() || color_trc > 0 { 2 } else { 0 };
        self.upload_planes(
            w,
            h,
            uv_w,
            uv_h,
            bpc,
            cs,
            color_trc,
            f.is_full_range(),
            false,
            y_stride_px,
            uv_stride_px,
            y,
            u,
            v,
            0,
            apply_cdef,
            grain_seed,
            grain_amp,
        );
    }

    #[cfg(target_arch = "arm")]
    pub fn upload_av1(&mut self, _f: &Av1Frame, _color_trc: u8) {}

    #[allow(clippy::too_many_arguments)]
    pub fn upload_yuv_planar(
        &mut self,
        w: u32,
        h: u32,
        uv_w: u32,
        uv_h: u32,
        bpc: u8,
        color_space: u8,
        color_trc: u8,
        full_range: bool,
        y_stride_px: i32,
        uv_stride_px: i32,
        y: &[u8],
        u: &[u8],
        v: &[u8],
    ) {
        self.upload_planes(
            w, h, uv_w, uv_h, bpc, color_space, color_trc, full_range, false, y_stride_px, uv_stride_px, y, u, v, 0, 0, 0, 0.0,
        );
    }

    #[allow(clippy::too_many_arguments)]
    pub fn upload_nv12_p010(
        &mut self,
        w: u32,
        h: u32,
        uv_w: u32,
        uv_h: u32,
        bpc: u8,
        color_space: u8,
        color_trc: u8,
        full_range: bool,
        y_stride_px: i32,
        uv_stride_px: i32,
        y: &[u8],
        uv: &[u8],
    ) {
        let sample_shift = if bpc > 8 { 6 } else { 0 };
        self.upload_planes(
            w, h, uv_w, uv_h, bpc, color_space, color_trc, full_range, true, y_stride_px, uv_stride_px, y, uv, &[], sample_shift, 0, 0, 0.0,
        );
    }

    #[allow(clippy::too_many_arguments)]
    fn upload_planes(
        &mut self,
        w: u32,
        h: u32,
        uv_w: u32,
        uv_h: u32,
        bpc: u8,
        color_space: u8,
        color_trc: u8,
        full_range: bool,
        semiplanar: bool,
        y_stride_px: i32,
        uv_stride_px: i32,
        y: &[u8],
        u: &[u8],
        v: &[u8],
        sample_shift: u32,
        apply_cdef: u32,
        grain_seed: u32,
        grain_amp: f32,
    ) {
        if w == 0 || h == 0 || uv_w == 0 || uv_h == 0 {
            return;
        }
        let ys_px = (y_stride_px.max(w as i32)) as u32;
        let uvs_px = (uv_stride_px.max(uv_w as i32)) as u32;
        let usage = wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST;

        if bpc > 8 && semiplanar && sample_shift == 6 && apply_cdef == 0 && self.device.features().contains(wgpu::Features::TEXTURE_FORMAT_16BIT_NORM) {
            // 10-bit P010 fast-path: upload as R16Unorm + Rg16Unorm so the GPU TMU does hardware
            // single-tap bilinear filtering via `yuv8_pipe` (zero manual 4-tap shader math).
            let y_bpr = ys_px * 2;
            let ty = TexSlot::ensure(&mut self.y8, &self.device, "y16-unorm", w, h, wgpu::TextureFormat::R16Unorm, usage);
            Self::write_2d(&self.queue, ty, y, w, h, y_bpr, w * 2);
            let uv_bpr = uvs_px * 4;
            let tu = TexSlot::ensure(&mut self.u8, &self.device, "uv16-unorm", uv_w, uv_h, wgpu::TextureFormat::Rg16Unorm, usage);
            Self::write_2d(&self.queue, tu, u, uv_w, uv_h, uv_bpr, uv_w * 4);
            self.mode = Some(UploadedMode::Yuv8);
            self.uniform_state = UniformData {
                uv_scale_y: [1.0, 1.0],
                uv_scale_uv: [1.0, 1.0],
                y_size: [w as i32, h as i32],
                uv_size: [uv_w as i32, uv_h as i32],
                apply_cdef: 0,
                grain_seed,
                grain_amp,
                bt2020: u32::from(color_space == 2),
                full_range: u32::from(full_range),
                semiplanar: 1,
                max_val: 255.0,
                bd_shift: 0,
                sample_shift: 0,
                color_space: u32::from(color_space),
                color_trc: u32::from(color_trc),
                rotation_quad: self.rotation_quad,
            };
        } else if bpc > 8 {
            let max_val = ((1u32 << bpc) - 1) as f32;
            let bd_shift = u32::from(bpc.saturating_sub(8));
            let y_bpr = ys_px * 2;
            let ty = TexSlot::ensure(&mut self.y16, &self.device, "y16", w, h, wgpu::TextureFormat::R16Uint, usage);
            Self::write_2d(&self.queue, ty, y, w, h, y_bpr, w * 2);

            if semiplanar {
                let uv_bpr = uvs_px * 4;
                let tu = TexSlot::ensure(&mut self.u16, &self.device, "uv16", uv_w, uv_h, wgpu::TextureFormat::Rg16Uint, usage);
                Self::write_2d(&self.queue, tu, u, uv_w, uv_h, uv_bpr, uv_w * 4);
            } else {
                let uv_bpr = uvs_px * 2;
                let tu = TexSlot::ensure(&mut self.u16, &self.device, "u16", uv_w, uv_h, wgpu::TextureFormat::R16Uint, usage);
                Self::write_2d(&self.queue, tu, u, uv_w, uv_h, uv_bpr, uv_w * 2);
                let tv = TexSlot::ensure(&mut self.v16, &self.device, "v16", uv_w, uv_h, wgpu::TextureFormat::R16Uint, usage);
                Self::write_2d(&self.queue, tv, v, uv_w, uv_h, uv_bpr, uv_w * 2);
            }

            self.mode = Some(UploadedMode::Yuv10);
            self.uniform_state = UniformData {
                uv_scale_y: [1.0, 1.0],
                uv_scale_uv: [1.0, 1.0],
                y_size: [w as i32, h as i32],
                uv_size: [uv_w as i32, uv_h as i32],
                apply_cdef,
                grain_seed,
                grain_amp,
                bt2020: u32::from(color_space == 2),
                full_range: u32::from(full_range),
                semiplanar: u32::from(semiplanar),
                max_val,
                bd_shift,
                sample_shift,
                color_space: u32::from(color_space),
                color_trc: u32::from(color_trc),
                rotation_quad: self.rotation_quad,
            };
        } else {
            let y_bpr = ys_px;
            let ty = TexSlot::ensure(&mut self.y8, &self.device, "y8", w, h, wgpu::TextureFormat::R8Unorm, usage);
            Self::write_2d(&self.queue, ty, y, w, h, y_bpr, w);

            if semiplanar {
                let uv_bpr = uvs_px * 2;
                let tu = TexSlot::ensure(&mut self.u8, &self.device, "uv8", uv_w, uv_h, wgpu::TextureFormat::Rg8Unorm, usage);
                Self::write_2d(&self.queue, tu, u, uv_w, uv_h, uv_bpr, uv_w * 2);
            } else {
                let uv_bpr = uvs_px;
                let tu = TexSlot::ensure(&mut self.u8, &self.device, "u8", uv_w, uv_h, wgpu::TextureFormat::R8Unorm, usage);
                Self::write_2d(&self.queue, tu, u, uv_w, uv_h, uv_bpr, uv_w);
                let tv = TexSlot::ensure(&mut self.v8, &self.device, "v8", uv_w, uv_h, wgpu::TextureFormat::R8Unorm, usage);
                Self::write_2d(&self.queue, tv, v, uv_w, uv_h, uv_bpr, uv_w);
            }

            self.mode = Some(UploadedMode::Yuv8);
            self.uniform_state = UniformData {
                uv_scale_y: [1.0, 1.0],
                uv_scale_uv: [1.0, 1.0],
                y_size: [w as i32, h as i32],
                uv_size: [uv_w as i32, uv_h as i32],
                apply_cdef,
                grain_seed,
                grain_amp,
                bt2020: u32::from(color_space == 2),
                full_range: u32::from(full_range),
                semiplanar: u32::from(semiplanar),
                max_val: 255.0,
                bd_shift: 0,
                sample_shift: 0,
                color_space: u32::from(color_space),
                color_trc: u32::from(color_trc),
                rotation_quad: self.rotation_quad,
            };
        }
    }

    fn write_2d(queue: &wgpu::Queue, tex: &wgpu::Texture, data: &[u8], w: u32, h: u32, bytes_per_row: u32, row_bytes: u32) {
        if w == 0 || h == 0 {
            return;
        }
        let min_need = (bytes_per_row as usize).saturating_mul(h as usize - 1).saturating_add(row_bytes as usize);
        if data.len() < min_need {
            return;
        }
        queue.write_texture(
            tex.as_image_copy(),
            data,
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(bytes_per_row),
                rows_per_image: Some(h),
            },
            wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
        );
    }

    fn yuv_pipe_and_bg(&self, mode: UploadedMode) -> Option<(&wgpu::RenderPipeline, wgpu::BindGroup)> {
        let cy = self.cdef_y.as_ref().unwrap_or(&self.dummy_cdef);
        let cuv = self.cdef_uv.as_ref().unwrap_or(&self.dummy_cdef);
        let (pipe, y, u, v) = match mode {
            UploadedMode::Yuv8 => {
                let y = self.y8.as_ref()?;
                let u = self.u8.as_ref()?;
                let v = if self.uniform_state.semiplanar != 0 {
                    &self.dummy_f8
                } else {
                    self.v8.as_ref().unwrap_or(&self.dummy_f8)
                };
                (&self.yuv8_pipe, y, u, v)
            }
            UploadedMode::Yuv10 => {
                let y = self.y16.as_ref()?;
                let u = self.u16.as_ref()?;
                let v = if self.uniform_state.semiplanar != 0 {
                    &self.dummy_u16
                } else {
                    self.v16.as_ref().unwrap_or(&self.dummy_u16)
                };
                (&self.yuv10_pipe, y, u, v)
            }
        };
        let key = (mode, y.id, u.id, v.id, cy.id, cuv.id);
        let mut cache = self.cached_yuv_bg.borrow_mut();
        if let Some((k, bg)) = cache.as_ref()
            && *k == key
        {
            return Some((pipe, bg.clone()));
        }
        let bgl = pipe.get_bind_group_layout(0);
        let bg = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("yuv-bg"),
            layout: &bgl,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: self.uniform_buf.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::Sampler(&self.sampler) },
                wgpu::BindGroupEntry { binding: 2, resource: wgpu::BindingResource::TextureView(&y.view) },
                wgpu::BindGroupEntry { binding: 3, resource: wgpu::BindingResource::TextureView(&u.view) },
                wgpu::BindGroupEntry { binding: 4, resource: wgpu::BindingResource::TextureView(&v.view) },
                wgpu::BindGroupEntry { binding: 5, resource: wgpu::BindingResource::TextureView(&cy.view) },
                wgpu::BindGroupEntry { binding: 6, resource: wgpu::BindingResource::TextureView(&cuv.view) },
            ],
        });
        *cache = Some((key, bg.clone()));
        Some((pipe, bg))
    }

    pub fn clear_ext_bg_cache(&mut self) {
        self.ext_bg_cache.clear();
    }

    fn write_uniform_if_changed(&self, bytes: [u8; 80]) {
        let mut last = self.last_uniform_bytes.borrow_mut();
        if last.as_ref() != Some(&bytes) {
            self.queue.write_buffer(&self.uniform_buf, 0, &bytes);
            *last = Some(bytes);
        }
    }

    pub fn draw_yuv(&self, encoder: &mut wgpu::CommandEncoder, dst_view: &wgpu::TextureView) {
        let Some(mode) = self.mode else { return };
        self.write_uniform_if_changed(self.uniform_state.to_bytes());
        let Some((pipe, bg)) = self.yuv_pipe_and_bg(mode) else { return };

        let mut rp = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("video-yuv-pass"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: dst_view,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: unsafe { wgpu::LoadOp::DontCare(wgpu::LoadOpDontCare::enabled()) },
                    store: wgpu::StoreOp::Store,
                },
            })],
            depth_stencil_attachment: None,
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        rp.set_pipeline(pipe);
        rp.set_bind_group(0, &bg, &[]);
        rp.draw(0..3, 0..1);
    }

    /// Renders uploaded YUV and (when visible) composites the tight-cropped subtitle quad inside
    /// the SAME TBDR render pass (zero extra `LoadOp::Load` pass, 0 extra DRAM tile round-trip).
    pub fn draw_yuv_with_sub(&self, encoder: &mut wgpu::CommandEncoder, dst_view: &wgpu::TextureView, dst_size: (u32, u32)) {
        let Some(mode) = self.mode else { return };
        self.write_uniform_if_changed(self.uniform_state.to_bytes());
        let Some((pipe, bg)) = self.yuv_pipe_and_bg(mode) else { return };
        let mut rp = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("video-yuv-sub-pass"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: dst_view,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: unsafe { wgpu::LoadOp::DontCare(wgpu::LoadOpDontCare::enabled()) },
                    store: wgpu::StoreOp::Store,
                },
            })],
            depth_stencil_attachment: None,
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        rp.set_pipeline(pipe);
        rp.set_bind_group(0, &bg, &[]);
        rp.draw(0..3, 0..1);
        self.draw_subtitle_in_pass(&mut rp, dst_size);
    }

    /// Renders zero-copy external bi-planar NV12 (`R8Unorm` + `Rg8Unorm`) or 10-bit P010
    /// (`R16Unorm`/`Rg16Unorm` hardware bilinear when supported, else `R16Uint`/`Rg16Uint`)
    /// directly through our YUV + HDR10-PQ/HLG WGSL pipeline with zero CPU pixel copies.
    #[allow(clippy::too_many_arguments)]
    pub fn draw_external_semiplanar(
        &mut self,
        encoder: &mut wgpu::CommandEncoder,
        y_view: &wgpu::TextureView,
        uv_view: &wgpu::TextureView,
        surface_key: u64,
        dst_view: &wgpu::TextureView,
        w: u32,
        h: u32,
        surf_w: u32,
        surf_h: u32,
        uv_w: u32,
        uv_h: u32,
        bpc: u8,
        unorm_16: bool,
        color_space: u8,
        color_trc: u8,
        full_range: bool,
        composite_sub_dst: Option<(u32, u32)>,
    ) {
        let is_u16_int = bpc > 8 && !unorm_16;
        let act_uv_w = w.div_ceil(2);
        let act_uv_h = h.div_ceil(2);
        let uniforms = UniformData {
            uv_scale_y: [(w as f32) / (surf_w.max(1) as f32), (h as f32) / (surf_h.max(1) as f32)],
            uv_scale_uv: [(act_uv_w as f32) / (uv_w.max(1) as f32), (act_uv_h as f32) / (uv_h.max(1) as f32)],
            y_size: [w as i32, h as i32],
            uv_size: [act_uv_w as i32, act_uv_h as i32],
            apply_cdef: 0,
            grain_seed: 0,
            grain_amp: 0.0,
            bt2020: u32::from(color_space == 2),
            full_range: u32::from(full_range),
            semiplanar: 1,
            max_val: if is_u16_int { 1023.0 } else { 255.0 },
            bd_shift: if is_u16_int { 2 } else { 0 },
            sample_shift: if is_u16_int { 6 } else { 0 },
            color_space: u32::from(color_space),
            color_trc: u32::from(color_trc),
            rotation_quad: self.rotation_quad,
        };
        self.write_uniform_if_changed(uniforms.to_bytes());
        let (pipe, dummy_v) = if is_u16_int {
            (&self.yuv10_pipe, &self.dummy_u16.view)
        } else {
            (&self.yuv8_pipe, &self.dummy_f8.view)
        };
        let bg = if surface_key != 0
            && let Some((_, cached)) = self.ext_bg_cache.iter().find(|(k, _)| *k == (surface_key, is_u16_int))
        {
            cached.clone()
        } else {
            let bgl = pipe.get_bind_group_layout(0);
            let created = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("ext-yuv-bg"),
                layout: &bgl,
                entries: &[
                    wgpu::BindGroupEntry { binding: 0, resource: self.uniform_buf.as_entire_binding() },
                    wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::Sampler(&self.sampler) },
                    wgpu::BindGroupEntry { binding: 2, resource: wgpu::BindingResource::TextureView(y_view) },
                    wgpu::BindGroupEntry { binding: 3, resource: wgpu::BindingResource::TextureView(uv_view) },
                    wgpu::BindGroupEntry { binding: 4, resource: wgpu::BindingResource::TextureView(dummy_v) },
                    wgpu::BindGroupEntry { binding: 5, resource: wgpu::BindingResource::TextureView(&self.dummy_cdef.view) },
                    wgpu::BindGroupEntry { binding: 6, resource: wgpu::BindingResource::TextureView(&self.dummy_cdef.view) },
                ],
            });
            if surface_key != 0 {
                if self.ext_bg_cache.len() >= 16 {
                    self.ext_bg_cache.remove(0);
                }
                self.ext_bg_cache.push(((surface_key, is_u16_int), created.clone()));
            }
            created
        };
        let mut rp = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("video-ext-yuv-pass"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: dst_view,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: unsafe { wgpu::LoadOp::DontCare(wgpu::LoadOpDontCare::enabled()) },
                    store: wgpu::StoreOp::Store,
                },
            })],
            depth_stencil_attachment: None,
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        rp.set_pipeline(pipe);
        rp.set_bind_group(0, &bg, &[]);
        rp.draw(0..3, 0..1);
        if let Some(dst_size) = composite_sub_dst {
            self.draw_subtitle_in_pass(&mut rp, dst_size);
        }
    }

    /// Copies NV12 / P010 planes from a GPU-resident `wgpu::Buffer` (e.g. CUDA->Vulkan external
    /// memory buffer) directly into internal Y/UV textures (100% VRAM-to-VRAM, 0 bytes CPU RAM).
    #[allow(clippy::too_many_arguments)]
    pub fn copy_nv12_p010_from_buffer(
        &mut self,
        encoder: &mut wgpu::CommandEncoder,
        buf: &wgpu::Buffer,
        w: u32,
        h: u32,
        bpc: u8,
        color_space: u8,
        color_trc: u8,
        full_range: bool,
        y_pitch: u32,
        uv_offset: u64,
        uv_pitch: u32,
    ) {
        let uv_w = w.div_ceil(2);
        let uv_h = h.div_ceil(2);
        let usage = wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST;
        if bpc > 8 && self.device.features().contains(wgpu::Features::TEXTURE_FORMAT_16BIT_NORM) {
            // 10-bit P010 VRAM fast-path: copy into R16Unorm + Rg16Unorm so the GPU TMU does
            // hardware single-tap bilinear filtering via `yuv8_pipe` (zero 4-tap shader math).
            let ty = TexSlot::ensure(&mut self.y8, &self.device, "y16-unorm", w, h, wgpu::TextureFormat::R16Unorm, usage);
            let tu = TexSlot::ensure(&mut self.u8, &self.device, "uv16-unorm", uv_w, uv_h, wgpu::TextureFormat::Rg16Unorm, usage);
            encoder.copy_buffer_to_texture(
                wgpu::TexelCopyBufferInfo {
                    buffer: buf,
                    layout: wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(y_pitch), rows_per_image: Some(h) },
                },
                ty.as_image_copy(),
                wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
            );
            encoder.copy_buffer_to_texture(
                wgpu::TexelCopyBufferInfo {
                    buffer: buf,
                    layout: wgpu::TexelCopyBufferLayout { offset: uv_offset, bytes_per_row: Some(uv_pitch), rows_per_image: Some(uv_h) },
                },
                tu.as_image_copy(),
                wgpu::Extent3d { width: uv_w, height: uv_h, depth_or_array_layers: 1 },
            );
            self.mode = Some(UploadedMode::Yuv8);
            self.uniform_state = UniformData {
                uv_scale_y: [1.0, 1.0],
                uv_scale_uv: [1.0, 1.0],
                y_size: [w as i32, h as i32],
                uv_size: [uv_w as i32, uv_h as i32],
                apply_cdef: 0,
                grain_seed: 0,
                grain_amp: 0.0,
                bt2020: u32::from(color_space == 2),
                full_range: u32::from(full_range),
                semiplanar: 1,
                max_val: 255.0,
                bd_shift: 0,
                sample_shift: 0,
                color_space: u32::from(color_space),
                color_trc: u32::from(color_trc),
                rotation_quad: self.rotation_quad,
            };
        } else if bpc > 8 {
            let ty = TexSlot::ensure(&mut self.y16, &self.device, "y16", w, h, wgpu::TextureFormat::R16Uint, usage);
            let tu = TexSlot::ensure(&mut self.u16, &self.device, "uv16", uv_w, uv_h, wgpu::TextureFormat::Rg16Uint, usage);
            encoder.copy_buffer_to_texture(
                wgpu::TexelCopyBufferInfo {
                    buffer: buf,
                    layout: wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(y_pitch), rows_per_image: Some(h) },
                },
                ty.as_image_copy(),
                wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
            );
            encoder.copy_buffer_to_texture(
                wgpu::TexelCopyBufferInfo {
                    buffer: buf,
                    layout: wgpu::TexelCopyBufferLayout { offset: uv_offset, bytes_per_row: Some(uv_pitch), rows_per_image: Some(uv_h) },
                },
                tu.as_image_copy(),
                wgpu::Extent3d { width: uv_w, height: uv_h, depth_or_array_layers: 1 },
            );
            self.mode = Some(UploadedMode::Yuv10);
            self.uniform_state = UniformData {
                uv_scale_y: [1.0, 1.0],
                uv_scale_uv: [1.0, 1.0],
                y_size: [w as i32, h as i32],
                uv_size: [uv_w as i32, uv_h as i32],
                apply_cdef: 0,
                grain_seed: 0,
                grain_amp: 0.0,
                bt2020: u32::from(color_space == 2),
                full_range: u32::from(full_range),
                semiplanar: 1,
                max_val: 1023.0,
                bd_shift: 2,
                sample_shift: 6,
                color_space: u32::from(color_space),
                color_trc: u32::from(color_trc),
                rotation_quad: self.rotation_quad,
            };
        } else {
            let ty = TexSlot::ensure(&mut self.y8, &self.device, "y8", w, h, wgpu::TextureFormat::R8Unorm, usage);
            let tu = TexSlot::ensure(&mut self.u8, &self.device, "uv8", uv_w, uv_h, wgpu::TextureFormat::Rg8Unorm, usage);
            encoder.copy_buffer_to_texture(
                wgpu::TexelCopyBufferInfo {
                    buffer: buf,
                    layout: wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(y_pitch), rows_per_image: Some(h) },
                },
                ty.as_image_copy(),
                wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
            );
            encoder.copy_buffer_to_texture(
                wgpu::TexelCopyBufferInfo {
                    buffer: buf,
                    layout: wgpu::TexelCopyBufferLayout { offset: uv_offset, bytes_per_row: Some(uv_pitch), rows_per_image: Some(uv_h) },
                },
                tu.as_image_copy(),
                wgpu::Extent3d { width: uv_w, height: uv_h, depth_or_array_layers: 1 },
            );
            self.mode = Some(UploadedMode::Yuv8);
            self.uniform_state = UniformData {
                uv_scale_y: [1.0, 1.0],
                uv_scale_uv: [1.0, 1.0],
                y_size: [w as i32, h as i32],
                uv_size: [uv_w as i32, uv_h as i32],
                apply_cdef: 0,
                grain_seed: 0,
                grain_amp: 0.0,
                bt2020: u32::from(color_space == 2),
                full_range: u32::from(full_range),
                semiplanar: 1,
                max_val: 255.0,
                bd_shift: 0,
                sample_shift: 0,
                color_space: u32::from(color_space),
                color_trc: u32::from(color_trc),
                rotation_quad: self.rotation_quad,
            };
        }
    }

    pub fn draw_rgba_tex(&self, encoder: &mut wgpu::CommandEncoder, src_view: &wgpu::TextureView, dst_view: &wgpu::TextureView) {
        self.draw_rgba_tex_rotated(encoder, src_view, dst_view, 0);
    }

    pub fn draw_rgba_tex_hdr_pq(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        src_view: &wgpu::TextureView,
        dst_view: &wgpu::TextureView,
        rotation_quad: u32,
    ) {
        let bg = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("rgba-hdr-pq-bg"),
            layout: &self.tex_bgl,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::Sampler(&self.sampler) },
                wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::TextureView(src_view) },
            ],
        });
        let mut rp = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("video-rgba-hdr-pq"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: dst_view,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: unsafe { wgpu::LoadOp::DontCare(wgpu::LoadOpDontCare::enabled()) },
                    store: wgpu::StoreOp::Store,
                },
            })],
            depth_stencil_attachment: None,
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        rp.set_pipeline(&self.rgba_hdr_pq_pipes[(rotation_quad & 3) as usize]);
        rp.set_bind_group(0, &bg, &[]);
        rp.draw(0..3, 0..1);
    }

    pub fn draw_rgba_tex_rotated(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        src_view: &wgpu::TextureView,
        dst_view: &wgpu::TextureView,
        rotation_quad: u32,
    ) {
        let bg = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("rgba-opaque-bg"),
            layout: &self.tex_bgl,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::Sampler(&self.sampler) },
                wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::TextureView(src_view) },
            ],
        });
        let mut rp = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("video-rgba-opaque"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: dst_view,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: unsafe { wgpu::LoadOp::DontCare(wgpu::LoadOpDontCare::enabled()) },
                    store: wgpu::StoreOp::Store,
                },
            })],
            depth_stencil_attachment: None,
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        rp.set_pipeline(&self.rgba_opaque_pipes[(rotation_quad & 3) as usize]);
        rp.set_bind_group(0, &bg, &[]);
        rp.draw(0..3, 0..1);
    }

    pub fn upload_subtitle(&mut self, w: u32, h: u32, rgba: &[u8]) {
        self.upload_subtitle_rect(0, 0, w, h, w.max(1), h.max(1), rgba);
    }

    /// Uploads a tightly cropped subtitle bitmap `(x, y, bw, bh)` within `(canvas_w, canvas_h)`
    /// and caches its `BindGroup` so steady-state frames do zero descriptor allocations.
    #[allow(clippy::too_many_arguments)]
    pub fn upload_subtitle_rect(
        &mut self,
        x: u32,
        y: u32,
        bw: u32,
        bh: u32,
        canvas_w: u32,
        canvas_h: u32,
        rgba: &[u8],
    ) {
        if bw == 0 || bh == 0 || canvas_w == 0 || canvas_h == 0 {
            self.sub_visible = false;
            return;
        }
        let usage = wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST;
        let realloc = self.sub_tex.as_ref().is_none_or(|s| s.w != bw || s.h != bh);
        let tex = TexSlot::ensure(&mut self.sub_tex, &self.device, "video-sub", bw, bh, wgpu::TextureFormat::Rgba8Unorm, usage);
        Self::write_2d(&self.queue, tex, rgba, bw, bh, bw * 4, bw * 4);
        if realloc || self.sub_bg.is_none() {
            let view = &self.sub_tex.as_ref().unwrap().view;
            self.sub_bg = Some(self.device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("sub-bg"),
                layout: &self.tex_bgl,
                entries: &[
                    wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::Sampler(&self.sampler) },
                    wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::TextureView(view) },
                ],
            }));
        }
        self.sub_norm_rect = [
            (x as f32 / canvas_w as f32).clamp(0.0, 1.0),
            (y as f32 / canvas_h as f32).clamp(0.0, 1.0),
            (bw as f32 / canvas_w as f32).clamp(0.0, 1.0),
            (bh as f32 / canvas_h as f32).clamp(0.0, 1.0),
        ];
        self.sub_visible = true;
    }

    pub fn clear_subtitle(&mut self) {
        self.sub_visible = false;
    }

    /// Composites the cached subtitle texture inside an already-open video `RenderPass`, using a
    /// tight viewport so only the ~5–10% of tiles containing subtitle pixels are shaded.
    pub fn draw_subtitle_in_pass<'a>(&'a self, rp: &mut wgpu::RenderPass<'a>, dst_size: (u32, u32)) {
        if !self.sub_visible {
            return;
        }
        let Some(bg) = self.sub_bg.as_ref() else { return };
        let (dw, dh) = (dst_size.0.max(1) as f32, dst_size.1.max(1) as f32);
        let vx = (self.sub_norm_rect[0] * dw).floor().clamp(0.0, dw - 1.0);
        let vy = (self.sub_norm_rect[1] * dh).floor().clamp(0.0, dh - 1.0);
        let vw = (self.sub_norm_rect[2] * dw).ceil().clamp(1.0, dw - vx);
        let vh = (self.sub_norm_rect[3] * dh).ceil().clamp(1.0, dh - vy);
        rp.set_viewport(vx, vy, vw, vh, 0.0, 1.0);
        rp.set_pipeline(&self.sub_pipe);
        rp.set_bind_group(0, bg, &[]);
        rp.draw(0..3, 0..1);
    }

    pub fn draw_subtitle(&self, encoder: &mut wgpu::CommandEncoder, dst_view: &wgpu::TextureView, dst_size: (u32, u32)) {
        if !self.sub_visible {
            return;
        }
        if self.sub_bg.is_none() {
            return;
        }
        let mut rp = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("video-sub-pass"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: dst_view,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Load,
                    store: wgpu::StoreOp::Store,
                },
            })],
            depth_stencil_attachment: None,
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        self.draw_subtitle_in_pass(&mut rp, dst_size);
    }

    /// Reads back an `Rgba8Unorm` texture to CPU `out` (`w * h * 4` bytes, tightly packed).
    pub fn readback_rgba(&mut self, tex: &wgpu::Texture, w: u32, h: u32, out: &mut Vec<u8>) -> Result<(), String> {
        if w == 0 || h == 0 {
            return Err("empty readback size".into());
        }
        let unpadded = w * 4;
        let align = wgpu::COPY_BYTES_PER_ROW_ALIGNMENT;
        let padded = unpadded.div_ceil(align) * align;
        let total_bytes = u64::from(padded) * u64::from(h);
        if self.readback_buf.as_ref().is_none_or(|(_, sz)| *sz < total_bytes) {
            let buf = self.device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("video-readback"),
                size: total_bytes,
                usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
                mapped_at_creation: false,
            });
            self.readback_buf = Some((buf, total_bytes));
        }
        let buf = &self.readback_buf.as_ref().unwrap().0;
        let mut enc = self.device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("video-readback-enc") });
        enc.copy_texture_to_buffer(
            tex.as_image_copy(),
            wgpu::TexelCopyBufferInfo {
                buffer: buf,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(padded),
                    rows_per_image: Some(h),
                },
            },
            wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
        );
        self.queue.submit([enc.finish()]);
        let slice = buf.slice(0..total_bytes);
        let (tx, rx) = std::sync::mpsc::channel();
        slice.map_async(wgpu::MapMode::Read, move |r| {
            let _ = tx.send(r);
        });
        let _ = self.device.poll(wgpu::PollType::wait_indefinitely());
        rx.recv().map_err(|_| "map_async cancelled")?.map_err(|e| format!("map_async: {e:?}"))?;
        let view = slice.get_mapped_range().map_err(|e| format!("map_range: {e:?}"))?;
        out.resize((unpadded * h) as usize, 0);
        for row in 0..h as usize {
            let src = row * padded as usize;
            let dst = row * unpadded as usize;
            out[dst..dst + unpadded as usize].copy_from_slice(&view[src..src + unpadded as usize]);
        }
        drop(view);
        buf.unmap();
        Ok(())
    }
}
