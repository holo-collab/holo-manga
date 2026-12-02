// Every step other than convolution. Settings come as 64 numbers (read with q, qf, qi);
// shapes are padded at the front to six dimensions. Most entry points make one output
// number per invocation, spread over a second dispatch dimension when there are many.

struct P { v: array<vec4<u32>, 16> }

@group(0) @binding(0) var<uniform> p: P;
@group(0) @binding(1) var<storage, read> a: array<f32>;
@group(0) @binding(2) var<storage, read> b: array<f32>;
@group(0) @binding(3) var<storage, read_write> y: array<f32>;
@group(0) @binding(4) var<storage, read> c: array<f32>;
@group(0) @binding(5) var<storage, read_write> y2: array<f32>;

fn q(i: u32) -> u32 { return p.v[i >> 2u][i & 3u]; }
fn qf(i: u32) -> f32 { return bitcast<f32>(q(i)); }
fn qi(i: u32) -> i32 { return bitcast<i32>(q(i)); }
fn at(g: vec3<u32>, nw: vec3<u32>) -> u32 { return g.x + g.y * nw.x * 256u; }

// Abramowitz and Stegun 7.1.26, good to about 1.5e-7.
fn erf1(x: f32) -> f32 {
    let z = abs(x);
    let t = 1.0 / (1.0 + 0.3275911 * z);
    let poly = t * (0.254829592 + t * (-0.284496736 + t * (1.421413741 + t * (-1.453152027 + t * 1.061405429))));
    return sign(x) * (1.0 - poly * exp(-z * z));
}

fn unary_f(op: u32, v: f32, lo: f32, hi: f32) -> f32 {
    switch op {
        case 1u: { return max(v, 0.0); }
        case 2u: { return 1.0 / (1.0 + exp(-v)); }
        case 3u: { return erf1(v); }
        case 4u: { return sqrt(v); }
        case 5u: { return clamp(lo * v + hi, 0.0, 1.0); }
        case 6u: { return log(v); }
        case 7u: { return sign(v); }
        case 8u: { return select(0.0, 1.0, v == 0.0); }
        case 9u: { return min(max(v, lo), hi); }
        case 10u: { return trunc(v); }
        case 11u: { return select(0.0, 1.0, v != 0.0); }
        case 12u: { return exp(v); }
        case 13u: { return tanh(v); }
        case 14u: { return -v; }
        case 15u: { return abs(v); }
        case 16u: { return floor(v); }
        case 17u: { return ceil(v); }
        case 18u: { return 1.0 / v; }
        case 19u: { return v * clamp(v / 6.0 + 0.5, 0.0, 1.0); }
        default: { return v; }
    }
}

fn power(x: f32, e: f32) -> f32 {
    if (e == 2.0) { return x * x; }
    if (e == 1.0) { return x; }
    if (e == 0.5) { return sqrt(x); }
    if (x < 0.0 && e == trunc(e)) {
        let r = pow(-x, e);
        return select(r, -r, (i32(e) & 1) == 1);
    }
    return pow(x, e);
}

// Whole-number division that rounds toward zero, exact for numbers below 2^24.
fn idiv(x: f32, z: f32) -> f32 {
    var d = trunc(x / z);
    let r = x - d * z;
    if (abs(r) >= abs(z)) { d += sign(x) * sign(z); }
    else if (r != 0.0 && sign(r) != sign(x)) { d -= sign(x) * sign(z); }
    return d;
}

fn binary_f(op: u32, x: f32, z: f32) -> f32 {
    switch op {
        case 0u: { return x + z; }
        case 1u: { return x - z; }
        case 2u: { return x * z; }
        case 3u: { return x / z; }
        case 4u: { return power(x, z); }
        case 5u: { return select(0.0, 1.0, x == z); }
        case 6u: { return select(0.0, 1.0, x != 0.0 && z != 0.0); }
        case 7u: {
            // The remainder takes the divisor's sign.
            let r = x - idiv(x, z) * z;
            return select(r, r + z, r != 0.0 && sign(r) != sign(z));
        }
        case 8u: { return x - idiv(x, z) * z; }
        case 9u: { return max(x, z); }
        case 10u: { return min(x, z); }
        case 11u: { return select(x * z, x, x >= 0.0); }
        case 12u: { return select(0.0, 1.0, x > z); }
        case 13u: { return select(0.0, 1.0, x < z); }
        case 14u: { return select(0.0, 1.0, x != 0.0 || z != 0.0); }
        case 15u: { return idiv(x, z); }
        default: { return x; }
    }
}

// q: 0 n, 1 op, 2-7 output dims, 8-13 strides of a, 14-19 strides of b (0 where repeated).
@compute @workgroup_size(256)
fn binary(@builtin(global_invocation_id) g: vec3<u32>, @builtin(num_workgroups) nw: vec3<u32>) {
    let i = at(g, nw);
    if (i >= q(0u)) { return; }
    var rest = i;
    var oa = 0u;
    var ob = 0u;
    for (var k = 5u; k < 6u; k--) {
        let d = q(2u + k);
        let co = rest % d;
        rest = rest / d;
        oa += co * q(8u + k);
        ob += co * q(14u + k);
    }
    y[i] = binary_f(q(1u), a[oa], b[ob]);
}

// q: 0 n, 1 op, 2 lo, 3 hi.
@compute @workgroup_size(256)
fn unary(@builtin(global_invocation_id) g: vec3<u32>, @builtin(num_workgroups) nw: vec3<u32>) {
    let i = at(g, nw);
    if (i >= q(0u)) { return; }
    y[i] = unary_f(q(1u), a[i], qf(2u), qf(3u));
}

// A box of numbers copied from a into y: transposing, slicing, joining, splitting,
// repeating and broadcasting are all this.
// q: 0 n, 1 start in a, 2 start in y, 3-8 box dims, 9-14 strides in a, 15-20 strides in y,
// 21-26 repeat lengths (0: none).
@compute @workgroup_size(256)
fn copy(@builtin(global_invocation_id) g: vec3<u32>, @builtin(num_workgroups) nw: vec3<u32>) {
    let i = at(g, nw);
    if (i >= q(0u)) { return; }
    var rest = i;
    var oa = qi(1u);
    var oy = q(2u);
    for (var k = 5u; k < 6u; k--) {
        let d = q(3u + k);
        let co = rest % d;
        rest = rest / d;
        let m = q(21u + k);
        let ca = select(co, co % m, m > 0u);
        oa += i32(ca) * qi(9u + k);
        oy += co * q(15u + k);
    }
    y[oy] = a[u32(oa)];
}

// q: 0 n, 1 index count, 2 inner, 3 length of the gathered axis.
@compute @workgroup_size(256)
fn gather(@builtin(global_invocation_id) g: vec3<u32>, @builtin(num_workgroups) nw: vec3<u32>) {
    let i = at(g, nw);
    if (i >= q(0u)) { return; }
    let nidx = q(1u);
    let inner = q(2u);
    let dax = q(3u);
    let r = i % inner;
    let j = (i / inner) % nidx;
    let o = i / (inner * nidx);
    var k = i32(b[j]);
    if (k < 0) { k += i32(dax); }
    y[i] = a[(o * dax + u32(k)) * inner + r];
}

// q: 0 n, 1 axis (of six), 2-7 output dims, 8-13 strides of a.
@compute @workgroup_size(256)
fn gather_elements(@builtin(global_invocation_id) g: vec3<u32>, @builtin(num_workgroups) nw: vec3<u32>) {
    let i = at(g, nw);
    if (i >= q(0u)) { return; }
    var rest = i;
    var oa = 0u;
    let axis = q(1u);
    for (var k = 5u; k < 6u; k--) {
        let d = q(2u + k);
        var co = rest % d;
        rest = rest / d;
        if (k == axis) {
            var ix = i32(b[i]);
            if (ix < 0) { ix += i32(q(14u)); }
            co = u32(ix);
        }
        oa += co * q(8u + k);
    }
    y[i] = a[oa];
}

var<workgroup> ta: array<f32, 256>;
var<workgroup> tb: array<f32, 256>;

// y = alpha * a x b (+ beta * c), batched with broadcasting over up to four leading dims.
// q: 0 M, 1 N, 2 K, 3 batches, 4-7 batch dims, 8-11 a batch strides, 12-15 b batch strides,
// 16 b transposed, 17 alpha, 18 has c, 19 c row stride, 20 c column stride, 21 a transposed, 22 beta,
// 23-25 an activation on the way out (as unary).
@compute @workgroup_size(16, 16, 1)
fn matmul(@builtin(local_invocation_id) l: vec3<u32>, @builtin(workgroup_id) wg: vec3<u32>) {
    let m = q(0u);
    let n = q(1u);
    let kk = q(2u);
    let row = wg.y * 16u + l.y;
    let col = wg.x * 16u + l.x;
    var rest = wg.z;
    var oa = 0u;
    var ob = 0u;
    for (var k = 3u; k < 4u; k--) {
        let d = q(4u + k);
        let co = rest % d;
        rest = rest / d;
        oa += co * q(8u + k);
        ob += co * q(12u + k);
    }
    let at_ = q(21u) == 1u;
    let bt = q(16u) == 1u;
    var acc = 0.0;
    for (var t = 0u; t < kk; t += 16u) {
        let ka = t + l.x;
        var va = 0.0;
        if (row < m && ka < kk) { va = a[oa + select(row * kk + ka, ka * m + row, at_)]; }
        ta[l.y * 16u + l.x] = va;
        let kb = t + l.y;
        var vb = 0.0;
        if (kb < kk && col < n) { vb = b[ob + select(kb * n + col, col * kk + kb, bt)]; }
        tb[l.y * 16u + l.x] = vb;
        workgroupBarrier();
        for (var j = 0u; j < 16u; j++) {
            acc += ta[l.y * 16u + j] * tb[j * 16u + l.x];
        }
        workgroupBarrier();
    }
    if (row < m && col < n) {
        var v = acc * qf(17u);
        if (q(18u) == 1u) { v += qf(22u) * c[row * q(19u) + col * q(20u)]; }
        y[(wg.z * m + row) * n + col] = unary_f(q(23u), v, qf(24u), qf(25u));
    }
}

// q: 0 n (outer x inner), 1 reduced length, 2 inner, 3 op (0 sum, 1 mean, 2 max, 3 min).
@compute @workgroup_size(256)
fn reduce(@builtin(global_invocation_id) g: vec3<u32>, @builtin(num_workgroups) nw: vec3<u32>) {
    let i = at(g, nw);
    if (i >= q(0u)) { return; }
    let red = q(1u);
    let inner = q(2u);
    let op = q(3u);
    let base = (i / inner) * red * inner + i % inner;
    var acc = a[base];
    for (var r = 1u; r < red; r++) {
        let v = a[base + r * inner];
        switch op {
            case 2u: { acc = max(acc, v); }
            case 3u: { acc = min(acc, v); }
            default: { acc += v; }
        }
    }
    if (op == 1u) { acc = acc / f32(red); }
    y[i] = acc;
}

// q: 0 n (outer x inner), 1 axis length, 2 inner.
@compute @workgroup_size(256)
fn softmax(@builtin(global_invocation_id) g: vec3<u32>, @builtin(num_workgroups) nw: vec3<u32>) {
    let i = at(g, nw);
    if (i >= q(0u)) { return; }
    let red = q(1u);
    let inner = q(2u);
    let base = (i / inner) * red * inner + i % inner;
    var mx = a[base];
    for (var r = 1u; r < red; r++) { mx = max(mx, a[base + r * inner]); }
    var sum = 0.0;
    for (var r = 0u; r < red; r++) { sum += exp(a[base + r * inner] - mx); }
    for (var r = 0u; r < red; r++) { y[base + r * inner] = exp(a[base + r * inner] - mx) / sum; }
}

// q: 0 rows, 1 row length, 2 epsilon, 3 has bias. b: scale, c: bias.
@compute @workgroup_size(256)
fn layer_norm(@builtin(global_invocation_id) g: vec3<u32>, @builtin(num_workgroups) nw: vec3<u32>) {
    let i = at(g, nw);
    if (i >= q(0u)) { return; }
    let d = q(1u);
    let base = i * d;
    var mean = 0.0;
    for (var r = 0u; r < d; r++) { mean += a[base + r]; }
    mean = mean / f32(d);
    var var_ = 0.0;
    for (var r = 0u; r < d; r++) { let e = a[base + r] - mean; var_ += e * e; }
    let inv = 1.0 / sqrt(var_ / f32(d) + qf(2u));
    let has_bias = q(3u) == 1u;
    for (var r = 0u; r < d; r++) {
        var v = (a[base + r] - mean) * inv * b[r];
        if (has_bias) { v += c[r]; }
        y[base + r] = v;
    }
}

// q: 0 n, 1 h, 2 w, 3 oh, 4 ow, 5 kh, 6 kw, 7 sh, 8 sw, 9 pad top, 10 pad left,
// 11 dh, 12 dw, 13 op (0 max, 1 average), 14 count padding in the average.
@compute @workgroup_size(256)
fn pool(@builtin(global_invocation_id) g: vec3<u32>, @builtin(num_workgroups) nw: vec3<u32>) {
    let i = at(g, nw);
    if (i >= q(0u)) { return; }
    let h = q(1u);
    let w = q(2u);
    let oh = q(3u);
    let ow = q(4u);
    let ox = i % ow;
    let oy = (i / ow) % oh;
    let plane = i / (ow * oh);
    let is_max = q(13u) == 0u;
    var acc = select(0.0, -3.4e38, is_max);
    var count = 0u;
    for (var ky = 0u; ky < q(5u); ky++) {
        let iy = i32(oy * q(7u) + ky * q(11u)) - i32(q(9u));
        for (var kx = 0u; kx < q(6u); kx++) {
            let ix = i32(ox * q(8u) + kx * q(12u)) - i32(q(10u));
            if (iy < 0 || iy >= i32(h) || ix < 0 || ix >= i32(w)) {
                if (q(14u) == 1u) { count++; }
                continue;
            }
            let v = a[(plane * h + u32(iy)) * w + u32(ix)];
            if (is_max) { acc = max(acc, v); } else { acc += v; }
            count++;
        }
    }
    if (!is_max) { acc = acc / f32(max(count, 1u)); }
    y[i] = acc;
}

fn source(o: u32, scale: f32, insz: u32, outsz: u32, mode: u32) -> f32 {
    switch mode {
        case 1u: { return (f32(o) + 0.5) / scale - 0.5; }
        case 2u: {
            if (outsz == 1u) { return 0.0; }
            return f32(o) * f32(insz - 1u) / f32(outsz - 1u);
        }
        case 3u: {
            if (outsz == 1u) { return 0.0; }
            return (f32(o) + 0.5) / scale - 0.5;
        }
        default: { return f32(o) / scale; }
    }
}

fn nearest(x: f32, how: u32, insz: u32) -> u32 {
    var r: f32;
    switch how {
        case 0u: { r = floor(x); }
        case 3u: { r = ceil(x); }
        case 2u: { r = floor(x + 0.5); }
        default: { r = select(round(x), floor(x), x - floor(x) == 0.5); }
    }
    return u32(clamp(r, 0.0, f32(insz - 1u)));
}

// Nearest-neighbour resizing of the last two dims.
// q: 0 n, 1 h, 2 w, 3 oh, 4 ow, 5 scale h, 6 scale w, 7 coordinate mode, 8 rounding.
@compute @workgroup_size(256)
fn resize(@builtin(global_invocation_id) g: vec3<u32>, @builtin(num_workgroups) nw: vec3<u32>) {
    let i = at(g, nw);
    if (i >= q(0u)) { return; }
    let h = q(1u);
    let w = q(2u);
    let oh = q(3u);
    let ow = q(4u);
    let ox = i % ow;
    let oy = (i / ow) % oh;
    let plane = i / (ow * oh);
    let ix = nearest(source(ox, qf(6u), w, ow, q(7u)), q(8u), w);
    let iy = nearest(source(oy, qf(5u), h, oh, q(7u)), q(8u), h);
    y[i] = a[(plane * h + iy) * w + ix];
}

fn pixel(base: u32, h: u32, w: u32, yy: f32, xx: f32) -> f32 {
    if (yy < 0.0 || xx < 0.0 || yy >= f32(h) || xx >= f32(w)) { return 0.0; }
    return a[base + u32(yy) * w + u32(xx)];
}

// Bilinear sampling at the places in b, zero outside the picture.
// q: 0 n, 1 channels, 2 h, 3 w, 4 oh, 5 ow, 6 corners aligned.
@compute @workgroup_size(256)
fn grid_sample(@builtin(global_invocation_id) g: vec3<u32>, @builtin(num_workgroups) nw: vec3<u32>) {
    let i = at(g, nw);
    if (i >= q(0u)) { return; }
    let ch = q(1u);
    let h = q(2u);
    let w = q(3u);
    let oh = q(4u);
    let ow = q(5u);
    let ox = i % ow;
    let oy = (i / ow) % oh;
    let cc = (i / (ow * oh)) % ch;
    let nb = i / (ow * oh * ch);
    let gi = ((nb * oh + oy) * ow + ox) * 2u;
    let gx = b[gi];
    let gy = b[gi + 1u];
    var fx: f32;
    var fy: f32;
    if (q(6u) == 1u) {
        fx = (gx + 1.0) * 0.5 * f32(w - 1u);
        fy = (gy + 1.0) * 0.5 * f32(h - 1u);
    } else {
        fx = ((gx + 1.0) * f32(w) - 1.0) * 0.5;
        fy = ((gy + 1.0) * f32(h) - 1.0) * 0.5;
    }
    let x0 = floor(fx);
    let y0 = floor(fy);
    let wx = fx - x0;
    let wy = fy - y0;
    let base = (nb * ch + cc) * h * w;
    let v00 = pixel(base, h, w, y0, x0);
    let v01 = pixel(base, h, w, y0, x0 + 1.0);
    let v10 = pixel(base, h, w, y0 + 1.0, x0);
    let v11 = pixel(base, h, w, y0 + 1.0, x0 + 1.0);
    y[i] = (v00 * (1.0 - wx) + v01 * wx) * (1.0 - wy) + (v10 * (1.0 - wx) + v11 * wx) * wy;
}

// The k biggest (or smallest) of each row, in order, with where they were. Each number
// counts how many come before it and goes to that place if it's among the first k.
// q: 0 n (rows x length), 1 length, 2 k, 3 largest.
@compute @workgroup_size(256)
fn topk(@builtin(global_invocation_id) g: vec3<u32>, @builtin(num_workgroups) nw: vec3<u32>) {
    let i = at(g, nw);
    if (i >= q(0u)) { return; }
    let len = q(1u);
    let k = q(2u);
    let largest = q(3u) == 1u;
    let row = i / len;
    let j = i % len;
    let v = a[i];
    let base = row * len;
    var rank = 0u;
    for (var t = 0u; t < len; t++) {
        let u = a[base + t];
        let ahead = select((u < v), (u > v), largest) || ((u == v) && (t < j));
        rank += select(0u, 1u, ahead);
    }
    if (rank < k) {
        y[row * k + rank] = v;
        y2[row * k + rank] = f32(j);
    }
}

// q: 0 n, 1 channels out, 2 h out, 3 w out, 4 block, 5 DCR order.
@compute @workgroup_size(256)
fn depth_to_space(@builtin(global_invocation_id) g: vec3<u32>, @builtin(num_workgroups) nw: vec3<u32>) {
    let i = at(g, nw);
    if (i >= q(0u)) { return; }
    let ch = q(1u);
    let h = q(2u);
    let w = q(3u);
    let bs = q(4u);
    let x = i % w;
    let yy = (i / w) % h;
    let cc = (i / (w * h)) % ch;
    let nb = i / (w * h * ch);
    let ih = h / bs;
    let iw = w / bs;
    let sub = (yy % bs) * bs + (x % bs);
    var ic = cc * bs * bs + sub;
    if (q(5u) == 1u) { ic = sub * ch + cc; }
    y[i] = a[((nb * ch * bs * bs + ic) * ih + yy / bs) * iw + x / bs];
}

var<workgroup> part: array<f32, 256>;

// Combines the 256 partial answers in pairs: 0 sum, 2 max, 3 min. Everyone gets the result.
fn combine(l: u32, v: f32, op: u32) -> f32 {
    part[l] = v;
    workgroupBarrier();
    for (var s = 128u; s > 0u; s = s >> 1u) {
        if (l < s) {
            let o = part[l + s];
            switch op {
                case 2u: { part[l] = max(part[l], o); }
                case 3u: { part[l] = min(part[l], o); }
                default: { part[l] = part[l] + o; }
            }
        }
        workgroupBarrier();
    }
    let r = part[0];
    workgroupBarrier();
    return r;
}

// Softmax along whole rows, one workgroup per row: precise for long rows.
// q: 0 rows, 1 row length.
@compute @workgroup_size(256)
fn softmax_rows(@builtin(local_invocation_id) l: vec3<u32>, @builtin(workgroup_id) wg: vec3<u32>, @builtin(num_workgroups) nw: vec3<u32>) {
    let row = wg.x + wg.y * nw.x;
    let live = row < q(0u);
    let len = q(1u);
    let base = row * len;
    var mx = -3.4e38;
    if (live) {
        for (var r = l.x; r < len; r += 256u) { mx = max(mx, a[base + r]); }
    }
    let m = combine(l.x, mx, 2u);
    var sum = 0.0;
    if (live) {
        for (var r = l.x; r < len; r += 256u) { sum += exp(a[base + r] - m); }
    }
    let total = combine(l.x, sum, 0u);
    if (live) {
        for (var r = l.x; r < len; r += 256u) { y[base + r] = exp(a[base + r] - m) / total; }
    }
}

// Reducing whole rows, one workgroup per row. q: 0 rows, 1 row length, 3 op (as reduce).
@compute @workgroup_size(256)
fn reduce_rows(@builtin(local_invocation_id) l: vec3<u32>, @builtin(workgroup_id) wg: vec3<u32>, @builtin(num_workgroups) nw: vec3<u32>) {
    let row = wg.x + wg.y * nw.x;
    let live = row < q(0u);
    let len = q(1u);
    let op = q(3u);
    let base = row * len;
    var acc = select(0.0, select(3.4e38, -3.4e38, op == 2u), op >= 2u);
    if (live) {
        for (var r = l.x; r < len; r += 256u) {
            let v = a[base + r];
            switch op {
                case 2u: { acc = max(acc, v); }
                case 3u: { acc = min(acc, v); }
                default: { acc += v; }
            }
        }
    }
    var total = combine(l.x, acc, select(0u, op, op >= 2u));
    if (op == 1u) { total = total / f32(len); }
    if (live && l.x == 0u) { y[row] = total; }
}
