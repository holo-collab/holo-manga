// Video upscalers run by the app itself on every computer: AMD FidelityFX Super Resolution 1 (EASU to
// enlarge, RCAS to sharpen) and NVIDIA Image Scaling v1.0.3, written for wgpu from the
// mpv versions in crates/desktop/assets/mpv (FSR.glsl, NVScaler.glsl), with their
// default settings. Both originals are under the MIT License (see those files).
// Each runs once per output pixel, reading the picture before it with textureLoad.

struct Params {
    // The size being drawn: x, y; z: RCAS sharpness (linear), w: unused.
    out: vec4<f32>,
    // NIS: sharpening strength min and range, limit min and range.
    nis: vec4<f32>,
};
struct Coef {
    // 64 phases x 8 taps (6 used), as two vec4 each.
    scaler: array<vec4<f32>, 128>,
    usm: array<vec4<f32>, 128>,
};

@group(0) @binding(0) var src: texture_2d<f32>;
@group(0) @binding(1) var samp: sampler;
@group(0) @binding(2) var<uniform> P: Params;
@group(0) @binding(3) var<uniform> C: Coef;
// NIS only: brightness, and edge weights, one per input pixel (made by nis_luma, nis_edges).
@group(0) @binding(4) var ytex: texture_2d<f32>;
@group(0) @binding(5) var etex: texture_2d<f32>;

@vertex
fn vs(@builtin(vertex_index) vi: u32) -> @builtin(position) vec4<f32> {
    let uv = vec2<f32>(f32((vi << 1u) & 2u), f32(vi & 2u));
    return vec4<f32>(uv.x * 2.0 - 1.0, 1.0 - uv.y * 2.0, 0.0, 1.0);
}

fn ld(p: vec2<i32>) -> vec3<f32> {
    let last = vec2<i32>(textureDimensions(src)) - vec2<i32>(1);
    return textureLoad(src, clamp(p, vec2<i32>(0), last), 0).rgb;
}

// ---- FSR 1: EASU ----

fn fsr_luma(c: vec3<f32>) -> f32 {
    return c.b * 0.5 + (c.r * 0.5 + c.g);
}

// One of the four 2x2 corners: its share of the edge direction (xy) and length (z).
fn easu_set(w: f32, la: f32, lb: f32, lc: f32, ld_: f32, le: f32) -> vec3<f32> {
    let dir_x = ld_ - lb;
    var len_x = clamp(abs(dir_x) / max(max(abs(ld_ - lc), abs(lc - lb)), 1e-8), 0.0, 1.0);
    len_x = len_x * len_x;
    let dir_y = le - la;
    var len_y = clamp(abs(dir_y) / max(max(abs(le - lc), abs(lc - la)), 1e-8), 0.0, 1.0);
    len_y = len_y * len_y;
    return vec3<f32>(dir_x, dir_y, len_x + len_y) * w;
}

// One of the 12 taps, weighted by the lanczos-like lobe stretched along the edge.
fn easu_tap(off: vec2<f32>, dir: vec2<f32>, len: vec2<f32>, lob: f32, clp: f32, c: vec3<f32>) -> vec4<f32> {
    var v = vec2<f32>(off.x * dir.x + off.y * dir.y, off.x * -dir.y + off.y * dir.x);
    v = v * len;
    let d2 = min(v.x * v.x + v.y * v.y, clp);
    var wb = 2.0 / 5.0 * d2 - 1.0;
    var wa = lob * d2 - 1.0;
    wb = wb * wb;
    wa = wa * wa;
    wb = 25.0 / 16.0 * wb - (25.0 / 16.0 - 1.0);
    let w = wb * wa;
    return vec4<f32>(c * w, w);
}

@fragment
fn easu(@builtin(position) pos: vec4<f32>) -> @location(0) vec4<f32> {
    // pos is the output pixel's middle; pp is where that falls among the input pixels.
    let scale = vec2<f32>(textureDimensions(src)) / P.out.xy;
    var pp = pos.xy * scale - 0.5;
    let fp = floor(pp);
    pp = pp - fp;
    let o = vec2<i32>(fp);
    //    b c
    //  e f g h
    //  i j k l
    //    n o
    let b = ld(o + vec2<i32>(0, -1));
    let c = ld(o + vec2<i32>(1, -1));
    let e = ld(o + vec2<i32>(-1, 0));
    let f = ld(o);
    let g = ld(o + vec2<i32>(1, 0));
    let h = ld(o + vec2<i32>(2, 0));
    let i = ld(o + vec2<i32>(-1, 1));
    let j = ld(o + vec2<i32>(0, 1));
    let k = ld(o + vec2<i32>(1, 1));
    let l = ld(o + vec2<i32>(2, 1));
    let n = ld(o + vec2<i32>(0, 2));
    let oo = ld(o + vec2<i32>(1, 2));
    let bl = fsr_luma(b);
    let cl = fsr_luma(c);
    let el = fsr_luma(e);
    let fl = fsr_luma(f);
    let gl = fsr_luma(g);
    let hl = fsr_luma(h);
    let il = fsr_luma(i);
    let jl = fsr_luma(j);
    let kl = fsr_luma(k);
    let ll = fsr_luma(l);
    let nl = fsr_luma(n);
    let ol = fsr_luma(oo);
    var acc = easu_set((1.0 - pp.x) * (1.0 - pp.y), bl, el, fl, gl, jl);
    acc = acc + easu_set(pp.x * (1.0 - pp.y), cl, fl, gl, hl, kl);
    acc = acc + easu_set((1.0 - pp.x) * pp.y, fl, il, jl, kl, nl);
    acc = acc + easu_set(pp.x * pp.y, gl, jl, kl, ll, ol);
    var dir = acc.xy;
    var len = acc.z;
    let dir2 = dir * dir;
    var dir_r = dir2.x + dir2.y;
    let zero = dir_r < 1.0 / 32768.0;
    dir_r = inverseSqrt(max(dir_r, 1e-30));
    if zero {
        dir_r = 1.0;
        dir.x = 1.0;
    }
    dir = dir * dir_r;
    len = len * 0.5;
    len = len * len;
    let stretch = (dir.x * dir.x + dir.y * dir.y) / max(abs(dir.x), abs(dir.y));
    let len2 = vec2<f32>(1.0 + (stretch - 1.0) * len, 1.0 - 0.5 * len);
    let lob = 0.5 + (1.0 / 4.0 - 0.04 - 0.5) * len;
    let clp = 1.0 / lob;
    var a = easu_tap(vec2<f32>(0.0, -1.0) - pp, dir, len2, lob, clp, b);
    a = a + easu_tap(vec2<f32>(1.0, -1.0) - pp, dir, len2, lob, clp, c);
    a = a + easu_tap(vec2<f32>(-1.0, 1.0) - pp, dir, len2, lob, clp, i);
    a = a + easu_tap(vec2<f32>(0.0, 1.0) - pp, dir, len2, lob, clp, j);
    a = a + easu_tap(vec2<f32>(0.0, 0.0) - pp, dir, len2, lob, clp, f);
    a = a + easu_tap(vec2<f32>(-1.0, 0.0) - pp, dir, len2, lob, clp, e);
    a = a + easu_tap(vec2<f32>(1.0, 1.0) - pp, dir, len2, lob, clp, k);
    a = a + easu_tap(vec2<f32>(2.0, 1.0) - pp, dir, len2, lob, clp, l);
    a = a + easu_tap(vec2<f32>(2.0, 0.0) - pp, dir, len2, lob, clp, h);
    a = a + easu_tap(vec2<f32>(1.0, 0.0) - pp, dir, len2, lob, clp, g);
    a = a + easu_tap(vec2<f32>(1.0, 2.0) - pp, dir, len2, lob, clp, oo);
    a = a + easu_tap(vec2<f32>(0.0, 2.0) - pp, dir, len2, lob, clp, n);
    // No ringing: stay within the four nearest input pixels.
    let lo = min(min(f, g), min(j, k));
    let hi = max(max(f, g), max(j, k));
    return vec4<f32>(clamp(a.rgb / a.w, lo, hi), 1.0);
}

// ---- FSR 1: RCAS (with the mpv version's noise guard and halo clamp) ----

const RCAS_LIMIT: f32 = 0.25 - 1.0 / 16.0;

@fragment
fn rcas(@builtin(position) pos: vec4<f32>) -> @location(0) vec4<f32> {
    let p = vec2<i32>(pos.xy);
    //   b
    // d e f
    //   h
    let b = ld(p + vec2<i32>(0, -1));
    let d = ld(p + vec2<i32>(-1, 0));
    let e = ld(p);
    let f = ld(p + vec2<i32>(1, 0));
    let h = ld(p + vec2<i32>(0, 1));
    let bl = fsr_luma(b);
    let dl = fsr_luma(d);
    let el = fsr_luma(e);
    let fl = fsr_luma(f);
    let hl = fsr_luma(h);
    let max_l = max(max(max(bl, dl), el), max(fl, hl));
    let min_l = min(min(min(bl, dl), el), min(fl, hl));
    var nz = 0.25 * (bl + dl + fl + hl) - el;
    nz = clamp(abs(nz) / max(max_l - min_l, 1e-7), 0.0, 1.0);
    nz = -0.5 * nz + 1.0;
    let mn4 = min(min(b, d), min(f, h));
    let mx4 = max(max(b, d), max(f, h));
    let mn5 = min(mn4, e);
    let mx5 = max(mx4, e);
    let limit = min(mn5 / max(mx4, vec3<f32>(1e-7)), (1.0 - mx5) / max(1.0 - mn4, vec3<f32>(1e-7)));
    var lobe = -min(RCAS_LIMIT, 0.25 * min(limit.r, min(limit.g, limit.b))) * P.out.z;
    lobe = lobe * nz;
    let pix = (lobe * (b + d + h + f) + e) / (4.0 * lobe + 1.0);
    return vec4<f32>(clamp(pix, mn5, mx5), 1.0);
}

// ---- NVIDIA Image Scaling v1.0.3 ----

const DETECT_RATIO: f32 = 2.0 * 1127.0 / 1024.0;
const DETECT_THRES: f32 = 64.0 / 1024.0;
const MIN_CONTRAST_RATIO: f32 = 2.0;
const RATIO_NORM: f32 = 1.0 / (10.0 - 2.0);
const SHARP_START_Y: f32 = 0.45;
const SHARP_SCALE_Y: f32 = 1.0 / (0.9 - 0.45);
const EPS: f32 = 1.0 / 255.0;

// The 6x6 brightness values around the output pixel, shared by the functions below
// rather than copied into each.
var<private> np: array<f32, 36>;

fn nis_y(p: vec2<i32>) -> f32 {
    return dot(ld(p), vec3<f32>(0.2126, 0.7152, 0.0722));
}

fn load_y(p: vec2<i32>) -> f32 {
    let last = vec2<i32>(textureDimensions(ytex)) - vec2<i32>(1);
    return textureLoad(ytex, clamp(p, vec2<i32>(0), last), 0).r;
}

// First step, once per input pixel: its brightness.
@fragment
fn nis_luma(@builtin(position) pos: vec4<f32>) -> @location(0) vec4<f32> {
    return vec4<f32>(nis_y(vec2<i32>(pos.xy)), 0.0, 0.0, 1.0);
}

// Second step, once per input pixel: how strongly an edge runs through it at 0, 90, 45
// and 135 degrees, from the 3x3 brightness around it.
@fragment
fn nis_edges(@builtin(position) pos: vec4<f32>) -> @location(0) vec4<f32> {
    let c = vec2<i32>(pos.xy);
    var q: array<f32, 9>;
    for (var y = 0; y < 3; y++) {
        for (var x = 0; x < 3; x++) {
            q[y * 3 + x] = load_y(c + vec2<i32>(x - 1, y - 1));
        }
    }
    let g_0 = abs(q[0] + q[1] + q[2] - q[6] - q[7] - q[8]);
    let g_45 = abs(q[3] + q[0] + q[1] - q[7] - q[8] - q[5]);
    let g_90 = abs(q[0] + q[3] + q[6] - q[2] - q[5] - q[8]);
    let g_135 = abs(q[3] + q[6] + q[7] - q[1] - q[2] - q[5]);
    let g_0_90_max = max(g_0, g_90);
    let g_0_90_min = min(g_0, g_90);
    let g_45_135_max = max(g_45, g_135);
    let g_45_135_min = min(g_45, g_135);
    if g_0_90_max + g_45_135_max == 0.0 {
        return vec4<f32>(0.0);
    }
    let e_0_90 = min(g_0_90_max / (g_0_90_max + g_45_135_max), 1.0);
    let e_45_135 = 1.0 - e_0_90;
    let c_0_90 = g_0_90_max > g_0_90_min * DETECT_RATIO && g_0_90_max > DETECT_THRES && g_0_90_max > g_45_135_min;
    let c_45_135 = g_45_135_max > g_45_135_min * DETECT_RATIO && g_45_135_max > DETECT_THRES && g_45_135_max > g_0_90_min;
    let c_g_0_90 = g_0_90_max == g_0;
    let c_g_45_135 = g_45_135_max == g_45;
    let both = c_0_90 && c_45_135;
    let f_e_0_90 = select(1.0, e_0_90, both);
    let f_e_45_135 = select(1.0, e_45_135, both);
    return vec4<f32>(
        select(0.0, f_e_0_90, c_0_90 && c_g_0_90),
        select(0.0, f_e_0_90, c_0_90 && !c_g_0_90),
        select(0.0, f_e_45_135, c_45_135 && c_g_45_135),
        select(0.0, f_e_45_135, c_45_135 && !c_g_45_135),
    );
}

// Lower sharpening where the contrast on either side differs a lot (ringing).
fn calc_lti(p: array<f32, 6>, phase: i32) -> f32 {
    let lower = phase <= 32;
    let a_min = min(min(p[1], p[2]), select(p[3], p[0], lower));
    let a_max = max(max(p[1], p[2]), select(p[3], p[0], lower));
    let b_min = min(min(p[3], p[4]), select(p[5], p[2], lower));
    let b_max = max(max(p[3], p[4]), select(p[5], p[2], lower));
    let a_cont = a_max - a_min;
    let b_cont = b_max - b_min;
    let ratio = max(a_cont, b_cont) / (min(a_cont, b_cont) + EPS);
    return 1.0 - clamp((ratio - MIN_CONTRAST_RATIO) * RATIO_NORM, 0.0, 1.0);
}

fn eval_poly6(p: array<f32, 6>, phase: i32) -> f32 {
    let a = vec4<f32>(p[0], p[1], p[2], p[3]);
    let b = vec2<f32>(p[4], p[5]);
    let y = dot(C.scaler[phase * 2], a) + dot(C.scaler[phase * 2 + 1].xy, b);
    var y_usm = dot(C.usm[phase * 2], a) + dot(C.usm[phase * 2 + 1].xy, b);
    let y_scale = 1.0 - clamp((y - SHARP_START_Y) * SHARP_SCALE_Y, 0.0, 1.0);
    y_usm = y_usm * (y_scale * P.nis.y + P.nis.x);
    let limit = (y_scale * P.nis.w + P.nis.z) * y;
    y_usm = min(limit, max(-limit, y_usm));
    y_usm = y_usm * calc_lti(p, phase);
    return y + y_usm;
}

// The plain 6x6 filter: down each column, then across.
fn filter_normal(phx: i32, phy: i32) -> f32 {
    let y0 = C.scaler[phy * 2];
    let y1 = C.scaler[phy * 2 + 1].xy;
    var cols: array<f32, 6>;
    for (var j = 0; j < 6; j++) {
        cols[j] = dot(y0, vec4<f32>(np[j], np[6 + j], np[12 + j], np[18 + j])) + dot(y1, vec2<f32>(np[24 + j], np[30 + j]));
    }
    return dot(C.scaler[phx * 2], vec4<f32>(cols[0], cols[1], cols[2], cols[3])) + dot(C.scaler[phx * 2 + 1].xy, vec2<f32>(cols[4], cols[5]));
}

fn pp(i: i32, j: i32) -> f32 {
    return np[i * 6 + j];
}

fn add_dir_filters(fx: f32, fy: f32, fx_int: i32, fy_int: i32, w: vec4<f32>) -> f32 {
    var f = 0.0;
    if w.x > 0.0 {
        var v: array<f32, 6>;
        for (var i = 0; i < 6; i++) {
            v[i] = mix(pp(i, 2), pp(i, 3), fx);
        }
        f = f + eval_poly6(v, fy_int) * w.x;
    }
    if w.y > 0.0 {
        var v: array<f32, 6>;
        for (var i = 0; i < 6; i++) {
            v[i] = mix(pp(2, i), pp(3, i), fy);
        }
        f = f + eval_poly6(v, fx_int) * w.y;
    }
    if w.z > 0.0 {
        var b45 = 0.5 + 0.5 * (fx - fy);
        var t: array<f32, 7>;
        t[1] = mix(pp(2, 1), pp(1, 2), b45);
        t[3] = mix(pp(3, 2), pp(2, 3), b45);
        t[5] = mix(pp(4, 3), pp(3, 4), b45);
        b45 = b45 - 0.5;
        let up = b45 >= 0.0;
        let a = select(pp(2, 0), pp(0, 2), up);
        let b = select(pp(3, 1), pp(1, 3), up);
        let c = select(pp(4, 2), pp(2, 4), up);
        let d = select(pp(5, 3), pp(3, 5), up);
        t[0] = mix(pp(1, 1), a, abs(b45));
        t[2] = mix(pp(2, 2), b, abs(b45));
        t[4] = mix(pp(3, 3), c, abs(b45));
        t[6] = mix(pp(4, 4), d, abs(b45));
        var p45 = fx + fy;
        let shift = select(0, 1, p45 >= 1.0);
        if p45 >= 1.0 {
            p45 = p45 - 1.0;
        }
        var v: array<f32, 6>;
        for (var i = 0; i < 6; i++) {
            v[i] = t[i + shift];
        }
        f = f + eval_poly6(v, i32(p45 * 64.0)) * w.z;
    }
    if w.w > 0.0 {
        var b135 = 0.5 * (fx + fy);
        var t: array<f32, 7>;
        t[1] = mix(pp(3, 1), pp(4, 2), b135);
        t[3] = mix(pp(2, 2), pp(3, 3), b135);
        t[5] = mix(pp(1, 3), pp(2, 4), b135);
        b135 = b135 - 0.5;
        let up = b135 >= 0.0;
        let a = select(pp(3, 0), pp(5, 2), up);
        let b = select(pp(2, 1), pp(4, 3), up);
        let c = select(pp(1, 2), pp(3, 4), up);
        let d = select(pp(0, 3), pp(2, 5), up);
        t[0] = mix(pp(4, 1), a, abs(b135));
        t[2] = mix(pp(3, 2), b, abs(b135));
        t[4] = mix(pp(2, 3), c, abs(b135));
        t[6] = mix(pp(1, 4), d, abs(b135));
        var p135 = 1.0 + (fx - fy);
        let shift = select(0, 1, p135 >= 1.0);
        if p135 >= 1.0 {
            p135 = p135 - 1.0;
        }
        var v: array<f32, 6>;
        for (var i = 0; i < 6; i++) {
            v[i] = t[i + shift];
        }
        f = f + eval_poly6(v, i32(p135 * 64.0)) * w.w;
    }
    return f;
}

@fragment
fn nis(@builtin(position) pos: vec4<f32>) -> @location(0) vec4<f32> {
    let size = vec2<f32>(textureDimensions(src));
    let scale = size / P.out.xy;
    let s = pos.xy * scale - 0.5;
    let base = floor(s);
    let fr = s - base;
    let fx_int = min(i32(fr.x * 64.0), 63);
    let fy_int = min(i32(fr.y * 64.0), 63);
    let o = vec2<i32>(base) - vec2<i32>(2);
    // The 6x6 brightness values around the spot, two up and left of it.
    // Read four at a time: each gather brings a 2x2 block (edges clamp, as the sampler does).
    for (var bi = 0; bi < 3; bi++) {
        for (var bj = 0; bj < 3; bj++) {
            let g = textureGather(0, ytex, samp, (vec2<f32>(o + vec2<i32>(bj * 2, bi * 2)) + 1.0) / size);
            let k = bi * 12 + bj * 2;
            np[k] = g.w;
            np[k + 1] = g.z;
            np[k + 6] = g.x;
            np[k + 7] = g.y;
        }
    }
    // The edge weights of the four input pixels around the spot, blended by the sampler.
    let w = textureSampleLevel(etex, samp, (base + 0.5 + fr) / size, 0.0);
    let base_weight = 1.0 - w.x - w.y - w.z - w.w;
    var y = filter_normal(fx_int, fy_int) * base_weight;
    y = y + add_dir_filters(fr.x, fr.y, fx_int, fy_int, w);
    // Colour from plain smoothing, moved to the sharpened brightness.
    let op = textureSampleLevel(src, samp, (s + 0.5) / size, 0.0).rgb;
    let corr = y - dot(op, vec3<f32>(0.2126, 0.7152, 0.0722));
    return vec4<f32>(clamp(op + corr, vec3<f32>(0.0), vec3<f32>(1.0)), 1.0);
}

// ---- Qualcomm Snapdragon GSR 1.0 (single-pass edge-adaptive mobile upscaler) ----
// Hardware bilinear center + 4 cardinal texel-offset taps with contrast-adaptive sharpening
// and anti-ringing clamp. Zero intermediate texture, single fragment pass.
@fragment
fn gsr(@builtin(position) pos: vec4<f32>) -> @location(0) vec4<f32> {
    let src_dim = vec2<f32>(textureDimensions(src));
    let inv = 1.0 / src_dim;
    let uv = pos.xy / P.out.xy;
    let c = textureSampleLevel(src, samp, uv, 0.0).rgb;
    let n = textureSampleLevel(src, samp, uv + vec2<f32>(0.0, -inv.y), 0.0).rgb;
    let s = textureSampleLevel(src, samp, uv + vec2<f32>(0.0, inv.y), 0.0).rgb;
    let w = textureSampleLevel(src, samp, uv + vec2<f32>(-inv.x, 0.0), 0.0).rgb;
    let e = textureSampleLevel(src, samp, uv + vec2<f32>(inv.x, 0.0), 0.0).rgb;
    let cl = fsr_luma(c);
    let nl = fsr_luma(n);
    let sl = fsr_luma(s);
    let wl = fsr_luma(w);
    let el = fsr_luma(e);
    let mn_l = min(min(min(nl, sl), min(wl, el)), cl);
    let mx_l = max(max(max(nl, sl), max(wl, el)), cl);
    let edge = mx_l - mn_l;
    // Directional gradient balance avoids amplifying stair-stepping on flat anime gradients.
    let gx = abs(el - wl);
    let gy = abs(sl - nl);
    let base = 0.25 * (n + s + w + e);
    let detail = c - base;
    let strength = clamp(edge * 2.5, 0.0, 1.0) * 0.65 * (1.0 - 0.35 * clamp(abs(gx - gy) / max(edge, 1e-4), 0.0, 1.0));
    let mn = min(min(min(n, s), min(w, e)), c);
    let mx = max(max(max(n, s), max(w, e)), c);
    let out_c = clamp(c + detail * strength, mn, mx);
    return vec4<f32>(out_c, 1.0);
}
